use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const ARTWORK_CACHE_LIMIT: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub start_unix: Option<i64>,
    pub end_unix: Option<i64>,
}

#[derive(Debug, Clone)]
struct RpcConfig {
    enabled: bool,
    client_id: String,
}

struct RpcInner {
    cfg: RpcConfig,
    status: String,
    stop: bool,
    thread_running: bool,
}

pub struct SpotifyRpcController {
    inner: Mutex<RpcInner>,
    cv: Condvar,
}

impl SpotifyRpcController {
    pub fn new(enabled: bool, client_id: String) -> Arc<Self> {
        let initial_status = compute_idle_status(enabled, &client_id);
        Arc::new(Self {
            inner: Mutex::new(RpcInner {
                cfg: RpcConfig { enabled, client_id },
                status: initial_status,
                stop: false,
                thread_running: false,
            }),
            cv: Condvar::new(),
        })
    }

    /// Updates config and spawns the background thread lazily only when active.
    pub fn update_config(self: &Arc<Self>, enabled: bool, client_id: String) {
        let should_spawn = {
            let mut g = self.inner.lock().unwrap();
            g.cfg.enabled = enabled;
            g.cfg.client_id = client_id;
            if !enabled || g.cfg.client_id.is_empty() {
                g.status = compute_idle_status(enabled, &g.cfg.client_id);
                false
            } else if !g.stop && !g.thread_running {
                g.thread_running = true;
                true
            } else {
                false
            }
        };
        self.cv.notify_all();
        if should_spawn {
            let ctrl = Arc::clone(self);
            if std::thread::Builder::new()
                .name("spotify-rpc".into())
                .spawn(move || run_loop(ctrl))
                .is_err()
            {
                self.inner.lock().unwrap().thread_running = false;
            }
        }
    }

    pub fn status(&self) -> String {
        self.inner.lock().unwrap().status.clone()
    }

    pub fn stop(&self) {
        let mut g = self.inner.lock().unwrap();
        g.stop = true;
        self.cv.notify_all();
    }

    fn set_status(&self, status: impl Into<String>) {
        self.inner.lock().unwrap().status = status.into();
    }

    /// Lazy spawn: only starts the COM/WinRT thread when `enabled && !client_id.is_empty()`.
    pub fn spawn(self: &Arc<Self>) {
        let should_spawn = {
            let mut g = self.inner.lock().unwrap();
            if g.stop || g.thread_running || !g.cfg.enabled || g.cfg.client_id.is_empty() {
                false
            } else {
                g.thread_running = true;
                true
            }
        };
        if should_spawn {
            let ctrl = Arc::clone(self);
            if std::thread::Builder::new()
                .name("spotify-rpc".into())
                .spawn(move || run_loop(ctrl))
                .is_err()
            {
                self.inner.lock().unwrap().thread_running = false;
            }
        }
    }
}

fn compute_idle_status(enabled: bool, client_id: &str) -> String {
    if !enabled {
        crate::i18n::tr("Выключен", "Disabled").to_string()
    } else if client_id.is_empty() {
        crate::i18n::tr("Не задан Application ID", "Application ID not set").to_string()
    } else {
        crate::i18n::tr("Запуск...", "Starting...").to_string()
    }
}

fn run_loop(ctrl: Arc<SpotifyRpcController>) {
    #[cfg(windows)]
    init_com_multithreaded();

    let mut discord: Option<DiscordIpcClient> = None;
    let mut active_client_id = String::new();
    let mut last_sent_track: Option<(String, String, String, Option<i64>)> = None;
    let mut has_active_presence = false;
    let mut artwork_cache: HashMap<(String, String), Option<String>> = HashMap::new();
    let mut nonce: u64 = 1;

    let http_agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(3))
        .user_agent("zapret-lite/0.1")
        .build();

    #[cfg(windows)]
    let mut smtc_manager: Option<
        windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
    > = None;

    loop {
        let (cfg, stop) = {
            let g = ctrl.inner.lock().unwrap();
            (g.cfg.clone(), g.stop)
        };
        if stop || !cfg.enabled || cfg.client_id.is_empty() {
            if let Some(mut dc) = discord.take() {
                if has_active_presence {
                    let _ = dc.clear_activity(&mut nonce);
                }
                dc.close();
            }
            if !stop {
                ctrl.set_status(compute_idle_status(cfg.enabled, &cfg.client_id));
            }
            // Exit thread cleanly so disabling Spotify RPC frees COM/WinRT & OS thread completely.
            ctrl.inner.lock().unwrap().thread_running = false;
            return;
        }

        if active_client_id != cfg.client_id {
            if let Some(mut dc) = discord.take() {
                if has_active_presence {
                    let _ = dc.clear_activity(&mut nonce);
                }
                dc.close();
            }
            active_client_id = cfg.client_id.clone();
            last_sent_track = None;
            has_active_presence = false;
        }

        #[cfg(windows)]
        let track = read_spotify_track(&mut smtc_manager);
        #[cfg(not(windows))]
        let track = read_spotify_track();
        match track {
            None => {
                if has_active_presence {
                    if let Some(dc) = discord.as_mut() {
                        if dc.clear_activity(&mut nonce).is_err() {
                            discord = None;
                        }
                    }
                    has_active_presence = false;
                    last_sent_track = None;
                }
                ctrl.set_status(crate::i18n::tr("Ожидание трека Spotify", "Waiting for Spotify track"));
            }
            Some(tr) => {
                if discord.is_none() {
                    match DiscordIpcClient::connect(&cfg.client_id) {
                        Ok(dc) => {
                            discord = Some(dc);
                            last_sent_track = None;
                        }
                        Err(_) => {
                            ctrl.set_status(crate::i18n::tr("Ожидание Discord", "Waiting for Discord"));
                            wait_poll(&ctrl);
                            continue;
                        }
                    }
                }

                // Quantize start_unix to 3s buckets so tiny SMTC jitter doesn't spam SET_ACTIVITY.
                let start_bucket = tr.start_unix.map(|s| s / 3);
                let key = (
                    tr.title.clone(),
                    tr.artist.clone(),
                    tr.album.clone(),
                    start_bucket,
                );

                if last_sent_track.as_ref() != Some(&key) {
                    let artwork = lookup_artwork_cached(
                        &http_agent,
                        &mut artwork_cache,
                        &tr.artist,
                        &tr.title,
                    );
                    let send_res = discord.as_mut().unwrap().set_activity(
                        &tr,
                        artwork.as_deref(),
                        &mut nonce,
                    );
                    match send_res {
                        Ok(()) => {
                            has_active_presence = true;
                            last_sent_track = Some(key);
                            let label = if tr.artist.is_empty() {
                                if crate::i18n::is_en() {
                                    format!("Listening: {}", tr.title)
                                } else {
                                    format!("Слушает: {}", tr.title)
                                }
                            } else if crate::i18n::is_en() {
                                format!("Listening: {} — {}", tr.artist, tr.title)
                            } else {
                                format!("Слушает: {} — {}", tr.artist, tr.title)
                            };
                            ctrl.set_status(label);
                        }
                        Err(_) => {
                            discord = None;
                            has_active_presence = false;
                            last_sent_track = None;
                            ctrl.set_status(crate::i18n::tr(
                                "Переподключение к Discord...",
                                "Reconnecting to Discord...",
                            ));
                        }
                    }
                }
            }
        }

        wait_poll(&ctrl);
    }
}

fn wait_poll(ctrl: &SpotifyRpcController) {
    let g = ctrl.inner.lock().unwrap();
    if !g.stop {
        let _ = ctrl.cv.wait_timeout(g, POLL_INTERVAL);
    }
}

pub fn is_spotify_aumid(aumid: &str) -> bool {
    let low = aumid.to_ascii_lowercase();
    low.contains("spotify.exe")
        || low.contains("spotifyab.spotifymusic")
        || low == "spotify"
}

#[cfg(windows)]
fn init_com_multithreaded() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

#[cfg(windows)]
fn read_spotify_track(
    cached_manager: &mut Option<
        windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
    >,
) -> Option<SpotifyTrack> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    if cached_manager.is_none() {
        *cached_manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()?
            .get()
            .ok();
    }
    let sessions = match cached_manager.as_ref()?.GetSessions() {
        Ok(s) => s,
        Err(_) => {
            *cached_manager = None;
            return None;
        }
    };
    let count = sessions.Size().ok()?;

    for i in 0..count {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let Ok(aumid) = session.SourceAppUserModelId() else {
            continue;
        };
        if !is_spotify_aumid(&aumid.to_string_lossy()) {
            continue;
        }
        let Ok(playback) = session.GetPlaybackInfo() else {
            return None;
        };
        let Ok(status) = playback.PlaybackStatus() else {
            return None;
        };
        if status != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
            return None;
        }

        let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
        let title = props.Title().ok()?.to_string_lossy().trim().to_string();
        if title.is_empty() {
            return None;
        }
        let artist = props
            .Artist()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        let album = props
            .AlbumTitle()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();

        let (start_unix, end_unix) = session
            .GetTimelineProperties()
            .ok()
            .and_then(|tl| {
                let start_ticks = tl.StartTime().ok()?.Duration;
                let end_ticks = tl.EndTime().ok()?.Duration;
                let pos_ticks = tl.Position().ok()?.Duration;
                let dur_secs = (end_ticks - start_ticks) / 10_000_000;
                let pos_secs = (pos_ticks - start_ticks) / 10_000_000;
                if dur_secs > 0 && pos_secs >= 0 && pos_secs <= dur_secs {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()?
                        .as_secs() as i64;
                    let start = now - pos_secs;
                    let end = start + dur_secs;
                    Some((Some(start), Some(end)))
                } else {
                    None
                }
            })
            .unwrap_or((None, None));

        return Some(SpotifyTrack {
            title,
            artist,
            album,
            start_unix,
            end_unix,
        });
    }

    None
}

#[cfg(not(windows))]
fn read_spotify_track() -> Option<SpotifyTrack> {
    None
}

struct DiscordIpcClient {
    pipe: File,
}

impl DiscordIpcClient {
    fn connect(client_id: &str) -> Result<Self, String> {
        let mut last_err = String::from("Discord IPC pipe not found");
        for idx in 0..=9 {
            let path = format!(r"\\?\pipe\discord-ipc-{idx}");
            match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(pipe) => {
                    let mut client = Self { pipe };
                    let handshake = json!({
                        "v": 1,
                        "client_id": client_id,
                    });
                    client.write_frame(OP_HANDSHAKE, &handshake)?;
                    let _ = client.read_frame()?;
                    return Ok(client);
                }
                Err(e) => {
                    last_err = format!("{path}: {e}");
                }
            }
        }
        Err(last_err)
    }

    fn set_activity(
        &mut self,
        track: &SpotifyTrack,
        artwork_url: Option<&str>,
        nonce: &mut u64,
    ) -> Result<(), String> {
        let payload = build_set_activity_payload(
            std::process::id(),
            Some(track),
            artwork_url,
            *nonce,
        );
        *nonce = nonce.wrapping_add(1);
        self.write_frame(OP_FRAME, &payload)?;
        let _ = self.read_frame()?;
        Ok(())
    }

    fn clear_activity(&mut self, nonce: &mut u64) -> Result<(), String> {
        let payload = build_set_activity_payload(std::process::id(), None, None, *nonce);
        *nonce = nonce.wrapping_add(1);
        self.write_frame(OP_FRAME, &payload)?;
        let _ = self.read_frame()?;
        Ok(())
    }

    fn close(mut self) {
        let _ = self.write_frame(OP_CLOSE, &json!({}));
    }

    fn write_frame(&mut self, opcode: u32, payload: &Value) -> Result<(), String> {
        let bytes = encode_ipc_frame(opcode, payload)?;
        self.pipe
            .write_all(&bytes)
            .map_err(|e| format!("write discord ipc: {e}"))?;
        self.pipe
            .flush()
            .map_err(|e| format!("flush discord ipc: {e}"))
    }

    fn read_frame(&mut self) -> Result<(u32, Value), String> {
        let mut header = [0u8; 8];
        self.pipe
            .read_exact(&mut header)
            .map_err(|e| format!("read discord ipc header: {e}"))?;
        let opcode = u32::from_le_bytes(header[0..4].try_into().unwrap());
        let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if len > 1024 * 1024 {
            return Err("discord ipc frame too large".into());
        }
        let mut buf = vec![0u8; len];
        self.pipe
            .read_exact(&mut buf)
            .map_err(|e| format!("read discord ipc body: {e}"))?;
        let val: Value = serde_json::from_slice(&buf)
            .map_err(|e| format!("parse discord ipc json: {e}"))?;
        Ok((opcode, val))
    }
}

pub fn encode_ipc_frame(opcode: u32, payload: &Value) -> Result<Vec<u8>, String> {
    let body = serde_json::to_vec(payload).map_err(|e| format!("encode ipc json: {e}"))?;
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

pub fn decode_ipc_frame(bytes: &[u8]) -> Result<(u32, Value), String> {
    if bytes.len() < 8 {
        return Err("frame shorter than 8 bytes".into());
    }
    let opcode = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if bytes.len() < 8 + len {
        return Err("truncated ipc frame".into());
    }
    let val: Value =
        serde_json::from_slice(&bytes[8..8 + len]).map_err(|e| format!("invalid json: {e}"))?;
    Ok((opcode, val))
}

fn clamp_rpc_text(s: &str) -> String {
    let trimmed = s.trim();
    let mut out: String = trimmed.chars().take(128).collect();
    if out.chars().count() == 1 {
        out.push(' ');
    }
    out
}

pub fn build_set_activity_payload(
    pid: u32,
    track: Option<&SpotifyTrack>,
    artwork_url: Option<&str>,
    nonce: u64,
) -> Value {
    let activity = match track {
        None => Value::Null,
        Some(tr) => {
            let mut obj = serde_json::Map::new();
            // Type 2 = Listening ("Слушает ...")
            obj.insert("type".into(), json!(2));
            obj.insert("details".into(), json!(clamp_rpc_text(&tr.title)));
            if !tr.artist.trim().is_empty() {
                obj.insert("state".into(), json!(clamp_rpc_text(&tr.artist)));
            }
            if let Some(url) = artwork_url.filter(|u| !u.is_empty()) {
                let large_text = if !tr.album.trim().is_empty() {
                    clamp_rpc_text(&tr.album)
                } else {
                    clamp_rpc_text(&tr.title)
                };
                obj.insert(
                    "assets".into(),
                    json!({
                        "large_image": url,
                        "large_text": large_text,
                    }),
                );
            }
            if let (Some(start), Some(end)) = (tr.start_unix, tr.end_unix) {
                obj.insert(
                    "timestamps".into(),
                    json!({
                        "start": start,
                        "end": end,
                    }),
                );
            }
            Value::Object(obj)
        }
    };

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity,
        },
        "nonce": nonce.to_string(),
    })
}

fn lookup_artwork_cached(
    agent: &ureq::Agent,
    cache: &mut HashMap<(String, String), Option<String>>,
    artist: &str,
    title: &str,
) -> Option<String> {
    let key = (artist.to_ascii_lowercase(), title.to_ascii_lowercase());
    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }
    if cache.len() >= ARTWORK_CACHE_LIMIT {
        cache.clear();
    }
    let query = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} {title}")
    };
    let url = format!(
        "https://itunes.apple.com/search?term={}&entity=song&limit=1",
        url_encode_query(&query)
    );
    let found = agent
        .get(&url)
        .call()
        .ok()
        .and_then(|resp| resp.into_string().ok())
        .and_then(|body| parse_itunes_artwork_url(&body));
    cache.insert(key, found.clone());
    found
}

pub fn url_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}

pub fn parse_itunes_artwork_url(body: &str) -> Option<String> {
    let val: Value = serde_json::from_str(body).ok()?;
    let url = val
        .get("results")?
        .as_array()?
        .first()?
        .get("artworkUrl100")?
        .as_str()?;
    Some(url.replace("100x100bb", "600x600bb"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotify_aumid_matching() {
        assert!(is_spotify_aumid("Spotify.exe"));
        assert!(is_spotify_aumid("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        assert!(!is_spotify_aumid("chrome.exe"));
        assert!(!is_spotify_aumid("msedge.exe"));
    }

    #[test]
    fn ipc_frame_roundtrip() {
        let payload = json!({"v": 1, "client_id": "123456789"});
        let encoded = encode_ipc_frame(OP_HANDSHAKE, &payload).unwrap();
        let (op, decoded) = decode_ipc_frame(&encoded).unwrap();
        assert_eq!(op, OP_HANDSHAKE);
        assert_eq!(decoded, payload);
    }

    #[test]
    fn set_activity_payload_listening_and_clear() {
        let track = SpotifyTrack {
            title: "A".into(),
            artist: "Daft Punk".into(),
            album: "Discovery".into(),
            start_unix: Some(1_700_000_000),
            end_unix: Some(1_700_000_200),
        };
        let p = build_set_activity_payload(42, Some(&track), Some("https://img.example/600.jpg"), 7);
        assert_eq!(p["cmd"], "SET_ACTIVITY");
        assert_eq!(p["args"]["pid"], 42);
        assert_eq!(p["args"]["activity"]["type"], 2);
        assert_eq!(p["args"]["activity"]["details"], "A ");
        assert_eq!(p["args"]["activity"]["state"], "Daft Punk");
        assert_eq!(
            p["args"]["activity"]["assets"]["large_image"],
            "https://img.example/600.jpg"
        );
        assert_eq!(p["args"]["activity"]["timestamps"]["end"], 1_700_000_200);

        let clear = build_set_activity_payload(42, None, None, 8);
        assert!(clear["args"]["activity"].is_null());
    }

    #[test]
    fn itunes_artwork_parsing_and_encoding() {
        assert_eq!(url_encode_query("Daft Punk"), "Daft+Punk");
        let sample = r#"{"resultCount":1,"results":[{"artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/Music/100x100bb.jpg"}]}"#;
        assert_eq!(
            parse_itunes_artwork_url(sample).as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/Music/600x600bb.jpg")
        );
    }
}
