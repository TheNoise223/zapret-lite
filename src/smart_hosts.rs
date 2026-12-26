use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MALW_HOSTS_URL: &str =
    "https://raw.githubusercontent.com/ImMALWARE/dns.malw.link/master/hosts";
pub const GEOHIDE_HOSTS_URL: &str = "https://dns.geohide.ru:8443/hosts";

/// Auto-disable SmartHosts if neither source responded for 3 days.
pub const SMART_HOSTS_STALE_SECS: u64 = 3 * 24 * 3600;

const SMART_START: &str = "# >>> zapret-lite SmartHosts >>>";
const SMART_END: &str = "# <<< zapret-lite SmartHosts <<<";
const YT_START: &str = "# >>> zapret-lite YouTubeThrottle >>>";
const YT_END: &str = "# <<< zapret-lite YouTubeThrottle <<<";

const MAX_HOSTS_BYTES: usize = 2 * 1024 * 1024;
const MAX_HOSTS_ENTRIES: usize = 8000;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SmartHostsState {
    pub active: bool,
    pub malw_ok: bool,
    pub geohide_ok: bool,
    pub last_any_ok_epoch: u64,
    pub last_check_epoch: u64,
    pub entries_count: usize,
    pub youtube_throttle_active: bool,
    pub youtube_blocked_count: usize,
    pub status_text: String,
    pub youtube_status_text: String,
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn state_path(root: &Path) -> PathBuf {
    root.join("configs").join("smart_hosts_state.json")
}

pub fn load_state(root: &Path) -> SmartHostsState {
    fs::read_to_string(state_path(root))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_state(root: &Path, st: &SmartHostsState) {
    let p = state_path(root);
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(st) {
        let _ = fs::write(p, json);
    }
}

pub fn windows_hosts_path() -> PathBuf {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(sys_root)
        .join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts")
}

fn build_http_agent(timeout_secs: u64) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new().timeout(Duration::from_secs(timeout_secs));
    let proxy_env = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .or_else(|_| std::env::var("HTTP_PROXY"))
        .or_else(|_| std::env::var("http_proxy"))
        .ok();
    if let Some(raw) = proxy_env.filter(|s| !s.trim().is_empty()) {
        if let Ok(proxy) = ureq::Proxy::new(raw.trim()) {
            builder = builder.proxy(proxy);
        }
    }
    builder.build()
}

pub fn parse_hosts_entries(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen_domains = HashSet::new();
    for line in raw.lines() {
        let clean = line.split('#').next().unwrap_or("").trim();
        if clean.is_empty() {
            continue;
        }
        let mut parts = clean.split_whitespace();
        let Some(ip_str) = parts.next() else {
            continue;
        };
        let Ok(ip) = ip_str.parse::<IpAddr>() else {
            continue;
        };
        if ip.is_loopback() || ip.is_unspecified() {
            continue;
        }
        for domain in parts {
            let d = domain.trim().to_ascii_lowercase();
            if d.is_empty()
                || d == "localhost"
                || d.ends_with(".local")
                || !d.contains('.')
                || !d
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
            {
                continue;
            }
            if seen_domains.insert(d.clone()) {
                out.push((ip.to_string(), d));
                if out.len() >= MAX_HOSTS_ENTRIES {
                    return out;
                }
            }
        }
    }
    out
}

pub fn upsert_hosts_section(
    existing: &str,
    start_marker: &str,
    end_marker: &str,
    body: Option<&str>,
) -> String {
    let mut kept_lines = Vec::new();
    let mut inside = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed == start_marker {
            inside = true;
            continue;
        }
        if trimmed == end_marker {
            inside = false;
            continue;
        }
        if !inside {
            kept_lines.push(line);
        }
    }

    while kept_lines.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
        kept_lines.pop();
    }

    let mut result = kept_lines.join("\r\n");
    if let Some(section) = body.filter(|b| !b.trim().is_empty()) {
        if !result.is_empty() {
            result.push_str("\r\n\r\n");
        }
        result.push_str(start_marker);
        result.push_str("\r\n");
        result.push_str(section.trim());
        result.push_str("\r\n");
        result.push_str(end_marker);
        result.push_str("\r\n");
    } else if !result.is_empty() {
        result.push_str("\r\n");
    }
    result
}

fn fetch_source(url: &str) -> Result<Vec<(String, String)>, String> {
    let agent = build_http_agent(5);
    let resp = agent
        .get(url)
        .set("User-Agent", "zapret-lite/1.7.0")
        .call()
        .map_err(|e| format!("{e}"))?;
    let mut buf = String::new();
    let mut reader = resp.into_reader();
    let mut limited = std::io::Read::take(&mut reader, MAX_HOSTS_BYTES as u64);
    std::io::Read::read_to_string(&mut limited, &mut buf).map_err(|e| format!("{e}"))?;
    let entries = parse_hosts_entries(&buf);
    if entries.is_empty() {
        return Err("пустой список".to_string());
    }
    Ok(entries)
}

pub fn load_youtube_bad_nodes(root: &Path) -> Vec<String> {
    let path = root.join("bin").join("lists").join("youtube-bad-nodes.txt");
    let raw = fs::read_to_string(path).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let clean = line.split('#').next().unwrap_or("").trim().to_ascii_lowercase();
        if clean.is_empty()
            || !clean.contains('.')
            || !clean
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            continue;
        }
        if seen.insert(clean.clone()) {
            out.push(clean);
        }
    }
    out
}

pub fn should_disable_smart_hosts(now: u64, last_any_ok_epoch: u64) -> bool {
    if last_any_ok_epoch == 0 {
        return true;
    }
    now.saturating_sub(last_any_ok_epoch) >= SMART_HOSTS_STALE_SECS
}

fn apply_hosts_sections(
    smart_body: Option<&str>,
    yt_body: Option<&str>,
) -> Result<(), String> {
    let hosts_path = windows_hosts_path();
    let existing = fs::read_to_string(&hosts_path)
        .map_err(|e| format!("Не удалось прочитать hosts: {e}"))?;

    let backup = hosts_path.with_extension("zapret-lite.bak");
    if !backup.exists() {
        let _ = fs::write(&backup, &existing);
    }

    let step1 = upsert_hosts_section(&existing, SMART_START, SMART_END, smart_body);
    let step2 = upsert_hosts_section(&step1, YT_START, YT_END, yt_body);

    if step2 != existing {
        fs::write(&hosts_path, step2)
            .map_err(|e| format!("Нет прав на запись hosts ({}): {e}", hosts_path.display()))?;
    }
    Ok(())
}

/// Runs SmartHosts auto-detection (MALW.link + GeoHide) and applies YouTubeThrottle
/// (127.0.0.2 blocks for throttled googlevideo CDN nodes) into Windows hosts.
pub fn refresh_all(root: &Path, youtube_throttle_enabled: bool) -> SmartHostsState {
    let mut st = load_state(root);
    let now = now_epoch();
    st.last_check_epoch = now;

    let malw_handle = std::thread::spawn(|| fetch_source(MALW_HOSTS_URL));
    let geo_handle = std::thread::spawn(|| fetch_source(GEOHIDE_HOSTS_URL));
    let malw = malw_handle
        .join()
        .unwrap_or_else(|_| Err("thread panic".into()));
    let geohide = geo_handle
        .join()
        .unwrap_or_else(|_| Err("thread panic".into()));
    st.malw_ok = malw.is_ok();
    st.geohide_ok = geohide.is_ok();

    let mut merged = Vec::new();
    let mut seen = HashSet::new();
    for src in [malw.ok(), geohide.ok()].into_iter().flatten() {
        for (ip, dom) in src {
            if seen.insert(dom.clone()) {
                merged.push(format!("{ip} {dom}"));
            }
        }
    }

    let smart_section = if !merged.is_empty() {
        st.last_any_ok_epoch = now;
        st.active = true;
        st.entries_count = merged.len();
        let src_label = match (st.malw_ok, st.geohide_ok) {
            (true, true) => "MALW.link + GeoHide",
            (true, false) => "MALW.link",
            (false, true) => "GeoHide",
            (false, false) => "нет",
        };
        st.status_text = format!("Активен ({src_label}, {} записей)", st.entries_count);
        Some(merged.join("\r\n"))
    } else if should_disable_smart_hosts(now, st.last_any_ok_epoch) {
        st.active = false;
        st.entries_count = 0;
        st.status_text = "Отключён (источники недоступны >3 дн.)".to_string();
        None
    } else {
        st.status_text = "Источники временно недоступны (кэш)".to_string();
        // Keep existing section until 3-day threshold expires
        return {
            let yt_section = build_youtube_section(root, youtube_throttle_enabled, &mut st);
            if let Ok(existing) = fs::read_to_string(windows_hosts_path()) {
                let updated =
                    upsert_hosts_section(&existing, YT_START, YT_END, yt_section.as_deref());
                if updated != existing {
                    let _ = fs::write(windows_hosts_path(), updated);
                }
            }
            save_state(root, &st);
            st
        };
    };

    let yt_section = build_youtube_section(root, youtube_throttle_enabled, &mut st);

    if let Err(err) = apply_hosts_sections(smart_section.as_deref(), yt_section.as_deref()) {
        st.status_text = format!("Ошибка hosts: {err}");
    }

    save_state(root, &st);
    st
}

fn build_youtube_section(
    root: &Path,
    enabled: bool,
    st: &mut SmartHostsState,
) -> Option<String> {
    if !enabled {
        st.youtube_throttle_active = false;
        st.youtube_blocked_count = 0;
        st.youtube_status_text = "Выключен".to_string();
        return None;
    }
    let nodes = load_youtube_bad_nodes(root);
    st.youtube_throttle_active = true;
    st.youtube_blocked_count = nodes.len();
    if nodes.is_empty() {
        st.youtube_status_text = "Включён (0 нод в списке)".to_string();
        None
    } else {
        st.youtube_status_text = format!("Активен ({} нод → 127.0.0.2)", nodes.len());
        let lines: Vec<String> = nodes.into_iter().map(|n| format!("127.0.0.2 {n}")).collect();
        Some(lines.join("\r\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_hosts_section_preserves_user_entries_and_replaces_cleanly() {
        let orig = "127.0.0.1 localhost\r\n192.168.1.5 my.nas\r\n";
        let added = upsert_hosts_section(orig, SMART_START, SMART_END, Some("1.2.3.4 example.com"));
        assert!(added.contains("192.168.1.5 my.nas"));
        assert!(added.contains("1.2.3.4 example.com"));

        let replaced =
            upsert_hosts_section(&added, SMART_START, SMART_END, Some("5.6.7.8 chat.openai.com"));
        assert!(!replaced.contains("1.2.3.4 example.com"));
        assert!(replaced.contains("5.6.7.8 chat.openai.com"));
        assert!(replaced.contains("192.168.1.5 my.nas"));

        let removed = upsert_hosts_section(&replaced, SMART_START, SMART_END, None);
        assert!(!removed.contains(SMART_START));
        assert!(!removed.contains("5.6.7.8 chat.openai.com"));
        assert!(removed.contains("192.168.1.5 my.nas"));
    }

    #[test]
    fn parse_hosts_filters_loopback_and_invalid_entries() {
        let raw = r#"
            # comment
            127.0.0.1 localhost
            0.0.0.0 ads.example.com
            104.18.1.1 chatgpt.com openai.com
            not-an-ip bad.com
        "#;
        let parsed = parse_hosts_entries(raw);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], ("104.18.1.1".into(), "chatgpt.com".into()));
        assert_eq!(parsed[1], ("104.18.1.1".into(), "openai.com".into()));
    }

    #[test]
    fn stale_threshold_disables_after_three_days() {
        let now = 1_800_000_000;
        assert!(should_disable_smart_hosts(now, 0));
        assert!(!should_disable_smart_hosts(now, now - 3600));
        assert!(should_disable_smart_hosts(now, now - SMART_HOSTS_STALE_SECS - 1));
    }
}
