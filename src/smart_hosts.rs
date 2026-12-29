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
    pub filtered_count: usize,
    pub youtube_throttle_active: bool,
    pub youtube_blocked_count: usize,
    pub status_text: String,
    pub youtube_status_text: String,
    pub external_hosts_warnings: Vec<String>,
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
        .set("User-Agent", concat!("zapret-lite/", env!("CARGO_PKG_VERSION")))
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

/// Strict guard matching `rrN---sn-<cluster>.googlevideo.com` as documented in
/// `bin/lists/youtube-bad-nodes.txt`. Prevents arbitrary domains from ever being
/// mapped to `127.0.0.2` through the YouTubeThrottle section.
pub fn is_googlevideo_node_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let Some(prefix_and_cluster) = h.strip_suffix(".googlevideo.com") else {
        return false;
    };
    let Some((rr, cluster)) = prefix_and_cluster.split_once("---sn-") else {
        return false;
    };
    let Some(digits) = rr.strip_prefix("rr") else {
        return false;
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if cluster.is_empty()
        || cluster.len() > 63
        || cluster.starts_with('-')
        || cluster.ends_with('-')
        || !cluster.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return false;
    }
    true
}

pub fn load_youtube_bad_nodes(root: &Path) -> Vec<String> {
    let path = root.join("bin").join("lists").join("youtube-bad-nodes.txt");
    let raw = fs::read_to_string(path).unwrap_or_default();
    parse_youtube_bad_nodes(&raw)
}

pub fn parse_youtube_bad_nodes(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in raw.lines() {
        let clean = line.split('#').next().unwrap_or("").trim().to_ascii_lowercase();
        if clean.is_empty() {
            continue;
        }
        if is_googlevideo_node_host(&clean) && seen.insert(clean.clone()) {
            out.push(clean);
        }
    }
    out
}

/// Detects active `googlevideo.com` loopback/unspecified entries outside zapret-lite's
/// managed `YouTubeThrottle` section (for example, leftover entries from legacy
/// `ZAPRET2-GUI SMART HOSTS`). Read-only diagnostics.
pub fn detect_unmanaged_googlevideo_blocks(hosts_text: &str) -> usize {
    let mut inside_yt = false;
    let mut seen = HashSet::new();
    for line in hosts_text.lines() {
        let trimmed = line.trim();
        if trimmed == YT_START {
            inside_yt = true;
            continue;
        }
        if trimmed == YT_END {
            inside_yt = false;
            continue;
        }
        if inside_yt {
            continue;
        }
        let clean = trimmed.split('#').next().unwrap_or("").trim();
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
        if !(ip.is_loopback() || ip.is_unspecified()) {
            continue;
        }
        for domain in parts {
            let d = domain.trim().to_ascii_lowercase();
            if d.ends_with(".googlevideo.com") {
                seen.insert(d);
            }
        }
    }
    seen.len()
}

pub fn should_disable_smart_hosts(now: u64, last_any_ok_epoch: u64) -> bool {
    if last_any_ok_epoch == 0 {
        return true;
    }
    now.saturating_sub(last_any_ok_epoch) >= SMART_HOSTS_STALE_SECS
}

/// Decodes Windows `hosts` bytes without losing Russian cp1251 comments.
pub fn decode_hosts_bytes(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.iter().map(|&b| cp1251_char(b)).collect()
}

fn cp1251_char(b: u8) -> char {
    match b {
        0x00..=0x7F => b as char,
        0xC0..=0xFF => char::from_u32(0x0410 + (b as u32 - 0xC0)).unwrap_or('\u{FFFD}'),
        _ => CP1251_HIGH[(b - 0x80) as usize],
    }
}

const CP1251_HIGH: [char; 64] = [
    'Ђ', 'Ѓ', '‚', 'ѓ', '„', '…', '†', '‡', '€', '‰', 'Љ', '‹', 'Њ', 'Ќ', 'Ћ', 'Џ',
    'ђ', '‘', '’', '“', '”', '•', '–', '—', '\u{FFFD}', '™', 'љ', '›', 'њ', 'ќ', 'ћ', 'џ',
    '\u{00A0}', 'Ў', 'ў', 'Ј', '¤', 'Ґ', '¦', '§', 'Ё', '©', 'Є', '«', '¬', '\u{00AD}', '®', 'Ї',
    '°', '±', 'І', 'і', 'ґ', 'µ', '¶', '·', 'ё', '№', 'є', '»', 'ј', 'Ѕ', 'ѕ', 'ї',
];

fn read_hosts_file_at(hosts_path: &Path) -> Result<String, String> {
    let bytes = fs::read(hosts_path)
        .map_err(|e| format!("Не удалось прочитать hosts ({}): {e}", hosts_path.display()))?;
    Ok(decode_hosts_bytes(&bytes))
}

fn write_hosts_file_atomic(hosts_path: &Path, content: &str) -> Result<(), String> {
    let tmp = hosts_path.with_extension("tmp.zapret-lite");
    let write_res = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, content.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Нет прав на запись hosts ({}): {e}", hosts_path.display()));
    }
    if let Err(e) = fs::rename(&tmp, hosts_path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Не удалось заменить hosts ({}): {e}", hosts_path.display()));
    }
    Ok(())
}

#[cfg(windows)]
fn flush_dns_cache() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let ipconfig = PathBuf::from(sys_root).join("System32").join("ipconfig.exe");
    let _ = std::process::Command::new(ipconfig)
        .arg("/flushdns")
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(not(windows))]
fn flush_dns_cache() {}

fn ensure_hosts_backup(hosts_path: &Path) {
    let backup = hosts_path.with_extension("zapret-lite.bak");
    if !backup.exists() {
        if let Ok(raw_bytes) = fs::read(hosts_path) {
            let _ = fs::write(&backup, raw_bytes);
        }
    }
}

fn apply_hosts_sections_to(
    hosts_path: &Path,
    smart_body: Option<&str>,
    yt_body: Option<&str>,
) -> Result<(bool, usize), String> {
    let existing = read_hosts_file_at(hosts_path)?;
    ensure_hosts_backup(hosts_path);

    let step1 = upsert_hosts_section(&existing, SMART_START, SMART_END, smart_body);
    let step2 = upsert_hosts_section(&step1, YT_START, YT_END, yt_body);
    let unmanaged_yt = detect_unmanaged_googlevideo_blocks(&step2);

    let changed = step2 != existing;
    if changed {
        write_hosts_file_atomic(hosts_path, &step2)?;
    }
    Ok((changed, unmanaged_yt))
}

fn apply_youtube_section_only_to(
    hosts_path: &Path,
    yt_body: Option<&str>,
) -> Result<(bool, usize), String> {
    let existing = read_hosts_file_at(hosts_path)?;
    ensure_hosts_backup(hosts_path);

    let updated = upsert_hosts_section(&existing, YT_START, YT_END, yt_body);
    let unmanaged_yt = detect_unmanaged_googlevideo_blocks(&updated);

    let changed = updated != existing;
    if changed {
        write_hosts_file_atomic(hosts_path, &updated)?;
    }
    Ok((changed, unmanaged_yt))
}

fn apply_hosts_sections(
    smart_body: Option<&str>,
    yt_body: Option<&str>,
) -> Result<usize, String> {
    let hosts_path = windows_hosts_path();
    let (changed, unmanaged_yt) = apply_hosts_sections_to(&hosts_path, smart_body, yt_body)?;
    if changed {
        flush_dns_cache();
    }
    Ok(unmanaged_yt)
}

fn apply_youtube_section_only(yt_body: Option<&str>) -> Result<usize, String> {
    let hosts_path = windows_hosts_path();
    let (changed, unmanaged_yt) = apply_youtube_section_only_to(&hosts_path, yt_body)?;
    if changed {
        flush_dns_cache();
    }
    Ok(unmanaged_yt)
}

/// Scans Windows `hosts` text outside zapret-lite managed sections (`SmartHosts` and
/// `YouTubeThrottle`) for active entries matching any domain (or subdomain) in `watched_domains`.
/// Never modifies or deletes anything — purely read-only diagnostics.
pub fn detect_external_hosts_conflicts(
    hosts_text: &str,
    watched_domains: &[String],
) -> Vec<String> {
    if watched_domains.is_empty() {
        return Vec::new();
    }
    let normalized_watched: Vec<String> = watched_domains
        .iter()
        .filter_map(|d| crate::lists::normalize_domain(d))
        .collect();
    if normalized_watched.is_empty() {
        return Vec::new();
    }

    let mut conflicts = Vec::new();
    let mut seen = HashSet::new();
    let mut inside_smart = false;
    let mut inside_yt = false;

    for line in hosts_text.lines() {
        let trimmed = line.trim();
        if trimmed == SMART_START {
            inside_smart = true;
            continue;
        }
        if trimmed == SMART_END {
            inside_smart = false;
            continue;
        }
        if trimmed == YT_START {
            inside_yt = true;
            continue;
        }
        if trimmed == YT_END {
            inside_yt = false;
            continue;
        }
        if inside_smart || inside_yt {
            continue;
        }

        let clean = trimmed.split('#').next().unwrap_or("").trim();
        if clean.is_empty() {
            continue;
        }
        let mut parts = clean.split_whitespace();
        let Some(ip_str) = parts.next() else {
            continue;
        };
        if ip_str.parse::<IpAddr>().is_err() {
            continue;
        }
        for domain in parts {
            let Some(dom) = crate::lists::normalize_domain(domain) else {
                continue;
            };
            if normalized_watched
                .iter()
                .any(|w| crate::lists::is_same_or_subdomain(&dom, w))
            {
                let item = format!("{ip_str} {dom}");
                if seen.insert(item.clone()) {
                    conflicts.push(item);
                }
            }
        }
    }

    conflicts
}

/// Reads the live Windows `hosts` file and returns any external conflicts for `watched_domains`.
pub fn scan_external_hosts_conflicts(watched_domains: &[String]) -> Vec<String> {
    let Ok(existing) = read_hosts_file_at(&windows_hosts_path()) else {
        return Vec::new();
    };
    detect_external_hosts_conflicts(&existing, watched_domains)
}

/// Pure formatter for the warning when a system HTTP proxy is enabled while
/// `YouTubeThrottle` relies on `hosts` (`127.0.0.2`), which proxies may bypass.
pub fn format_proxy_youtube_throttle_warning(
    proxy_enable: bool,
    proxy_server: &str,
    youtube_throttle_enabled: bool,
) -> Option<String> {
    let server = proxy_server.trim();
    if !youtube_throttle_enabled || !proxy_enable || server.is_empty() {
        return None;
    }
    Some(if crate::i18n::is_en() {
        format!(
            "System proxy is enabled ({server}): apps routed through it may bypass YouTubeThrottle hosts blocking (127.0.0.2)."
        )
    } else {
        format!(
            "Включён системный прокси ({server}): приложения, работающие через него, могут обходить hosts-блокировку YouTubeThrottle (127.0.0.2)."
        )
    })
}

#[cfg(windows)]
fn read_hkcu_internet_settings_proxy() -> Option<(bool, String)> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    const ERROR_SUCCESS: i32 = 0;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let subkey: &[u16] = &[
        b'S' as u16, b'o' as u16, b'f' as u16, b't' as u16, b'w' as u16, b'a' as u16, b'r' as u16,
        b'e' as u16, b'\\' as u16, b'M' as u16, b'i' as u16, b'c' as u16, b'r' as u16, b'o' as u16,
        b's' as u16, b'o' as u16, b'f' as u16, b't' as u16, b'\\' as u16, b'W' as u16, b'i' as u16,
        b'n' as u16, b'd' as u16, b'o' as u16, b'w' as u16, b's' as u16, b'\\' as u16, b'C' as u16,
        b'u' as u16, b'r' as u16, b'r' as u16, b'e' as u16, b'n' as u16, b't' as u16, b'V' as u16,
        b'e' as u16, b'r' as u16, b's' as u16, b'i' as u16, b'o' as u16, b'n' as u16, b'\\' as u16,
        b'I' as u16, b'n' as u16, b't' as u16, b'e' as u16, b'r' as u16, b'n' as u16, b'e' as u16,
        b't' as u16, b' ' as u16, b'S' as u16, b'e' as u16, b't' as u16, b't' as u16, b'i' as u16,
        b'n' as u16, b'g' as u16, b's' as u16, 0,
    ];
    let enable_name: &[u16] = &[
        b'P' as u16, b'r' as u16, b'o' as u16, b'x' as u16, b'y' as u16, b'E' as u16, b'n' as u16,
        b'a' as u16, b'b' as u16, b'l' as u16, b'e' as u16, 0,
    ];
    let mut enable_val: u32 = 0;
    let mut enable_size: u32 = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            enable_name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut enable_val as *mut u32).cast::<c_void>(),
            &mut enable_size,
        )
    };
    if st != ERROR_SUCCESS || enable_val == 0 {
        return Some((false, String::new()));
    }

    let server_name: &[u16] = &[
        b'P' as u16, b'r' as u16, b'o' as u16, b'x' as u16, b'y' as u16, b'S' as u16, b'e' as u16,
        b'r' as u16, b'v' as u16, b'e' as u16, b'r' as u16, 0,
    ];
    let mut buf = [0u16; 260];
    let mut buf_bytes = (buf.len() * std::mem::size_of::<u16>()) as u32;
    let st2 = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            server_name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast::<c_void>(),
            &mut buf_bytes,
        )
    };
    if st2 != ERROR_SUCCESS {
        return Some((true, String::new()));
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some((true, String::from_utf16_lossy(&buf[..len])))
}

#[cfg(not(windows))]
fn read_hkcu_internet_settings_proxy() -> Option<(bool, String)> {
    None
}

/// Checks WinINET system proxy settings when `youtube_throttle_enabled` is true.
/// Zero overhead when `YouTubeThrottle` is disabled.
pub fn detect_system_proxy_youtube_warning(youtube_throttle_enabled: bool) -> Option<String> {
    if !youtube_throttle_enabled {
        return None;
    }
    let (enabled, server) = read_hkcu_internet_settings_proxy()?;
    format_proxy_youtube_throttle_warning(enabled, &server, true)
}

/// Filters `(ip, domain)` entries removing any domain (or subdomain) listed in `excluded_domains`.
pub fn filter_hosts_entries(
    entries: Vec<(String, String)>,
    excluded_domains: &[String],
) -> (Vec<(String, String)>, usize) {
    if excluded_domains.is_empty() {
        return (entries, 0);
    }
    let normalized_excl: Vec<String> = excluded_domains
        .iter()
        .filter_map(|d| crate::lists::normalize_domain(d))
        .collect();
    if normalized_excl.is_empty() {
        return (entries, 0);
    }

    let mut kept = Vec::with_capacity(entries.len());
    let mut filtered = 0usize;
    for (ip, dom) in entries {
        let excluded = normalized_excl
            .iter()
            .any(|ex| crate::lists::is_same_or_subdomain(&dom, ex));
        if excluded {
            filtered += 1;
        } else {
            kept.push((ip, dom));
        }
    }
    (kept, filtered)
}

fn mark_youtube_apply_error(st: &mut SmartHostsState, err: &str) {
    st.youtube_throttle_active = false;
    st.youtube_blocked_count = 0;
    st.youtube_status_text = if crate::i18n::is_en() {
        format!("hosts error: {err}")
    } else {
        format!("Ошибка hosts: {err}")
    };
}

fn annotate_unmanaged_youtube(st: &mut SmartHostsState, enabled: bool, unmanaged_yt: usize) {
    if !enabled && unmanaged_yt > 0 {
        st.youtube_status_text = if crate::i18n::is_en() {
            format!("Disabled (external googlevideo entries in hosts: {unmanaged_yt})")
        } else {
            format!("Выключен (внешних записей googlevideo в hosts: {unmanaged_yt})")
        };
    }
}

pub fn is_hosts_error_status(s: &str) -> bool {
    s.starts_with("Ошибка") || s.starts_with("hosts error")
}

pub fn is_disabled_status(s: &str) -> bool {
    s.starts_with("Выключен") || s.starts_with("Disabled")
}

fn format_smart_hosts_active(st: &SmartHostsState) -> String {
    let en = crate::i18n::is_en();
    let src_label = match (st.malw_ok, st.geohide_ok) {
        (true, true) => "MALW.link + GeoHide",
        (true, false) => "MALW.link",
        (false, true) => "GeoHide",
        (false, false) => {
            if en {
                "none"
            } else {
                "нет"
            }
        }
    };
    if st.filtered_count > 0 {
        if en {
            format!(
                "Active ({src_label}, {} entries, {} excluded)",
                st.entries_count, st.filtered_count
            )
        } else {
            format!(
                "Активен ({src_label}, {} записей, исключено {})",
                st.entries_count, st.filtered_count
            )
        }
    } else if en {
        format!("Active ({src_label}, {} entries)", st.entries_count)
    } else {
        format!("Активен ({src_label}, {} записей)", st.entries_count)
    }
}

/// Re-renders cached status text in the active language without hitting network or disk.
pub fn localize_state(st: &mut SmartHostsState, smart_hosts_enabled: bool, youtube_enabled: bool) {
    let en = crate::i18n::is_en();
    if !is_hosts_error_status(&st.status_text) {
        if !smart_hosts_enabled {
            st.status_text = crate::i18n::tr("Отключён пользователем", "Disabled by user").to_string();
        } else if st.active && st.entries_count > 0 {
            st.status_text = format_smart_hosts_active(st);
        } else if st.last_check_epoch > 0 && should_disable_smart_hosts(now_epoch(), st.last_any_ok_epoch) {
            st.status_text = crate::i18n::tr(
                "Отключён (источники недоступны >3 дн.)",
                "Disabled (sources unreachable >3d)",
            )
            .to_string();
        } else if st.last_check_epoch > 0 && !st.malw_ok && !st.geohide_ok {
            st.status_text = crate::i18n::tr(
                "Источники временно недоступны (кэш)",
                "Sources temporarily unreachable (cached)",
            )
            .to_string();
        } else {
            st.status_text = crate::i18n::tr("Ожидает проверки", "Waiting for check").to_string();
        }
    }

    if !is_hosts_error_status(&st.youtube_status_text) {
        if !youtube_enabled {
            st.youtube_status_text = crate::i18n::tr("Выключен", "Disabled").to_string();
        } else if st.youtube_throttle_active && st.youtube_blocked_count > 0 {
            st.youtube_status_text = if en {
                format!("Active ({} nodes → 127.0.0.2)", st.youtube_blocked_count)
            } else {
                format!("Активен ({} нод → 127.0.0.2)", st.youtube_blocked_count)
            };
        } else if st.last_check_epoch > 0 {
            st.youtube_status_text = crate::i18n::tr(
                "Включён (0 валидных нод в списке)",
                "Enabled (0 valid nodes in list)",
            )
            .to_string();
        } else {
            st.youtube_status_text =
                crate::i18n::tr("Включён (применяется)", "Enabled (applying)").to_string();
        }
    }
}

/// Runs SmartHosts (MALW.link + GeoHide, when enabled) with domain exclusions and applies
/// YouTubeThrottle (127.0.0.2 blocks for throttled googlevideo CDN nodes) into Windows hosts.
pub fn refresh_all(
    root: &Path,
    smart_hosts_enabled: bool,
    youtube_throttle_enabled: bool,
    excluded_domains: &[String],
    watched_conflict_domains: &[String],
) -> SmartHostsState {
    let mut st = load_state(root);
    let now = now_epoch();
    st.last_check_epoch = now;
    st.external_hosts_warnings = scan_external_hosts_conflicts(watched_conflict_domains);

    if !smart_hosts_enabled {
        st.active = false;
        st.entries_count = 0;
        st.filtered_count = 0;
        st.status_text = crate::i18n::tr("Отключён пользователем", "Disabled by user").to_string();
        let yt_section = build_youtube_section(root, youtube_throttle_enabled, &mut st);
        match apply_hosts_sections(None, yt_section.as_deref()) {
            Ok(unmanaged_yt) => {
                annotate_unmanaged_youtube(&mut st, youtube_throttle_enabled, unmanaged_yt);
            }
            Err(err) => {
                st.status_text = if crate::i18n::is_en() {
                    format!("hosts error: {err}")
                } else {
                    format!("Ошибка hosts: {err}")
                };
                mark_youtube_apply_error(&mut st, &err);
            }
        }
        save_state(root, &st);
        return st;
    }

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

    let mut raw_merged = Vec::new();
    let mut seen = HashSet::new();
    for src in [malw.ok(), geohide.ok()].into_iter().flatten() {
        for (ip, dom) in src {
            if seen.insert(dom.clone()) {
                raw_merged.push((ip, dom));
            }
        }
    }

    let fetched_any = !raw_merged.is_empty();
    let (filtered_entries, filtered_count) = filter_hosts_entries(raw_merged, excluded_domains);
    let merged: Vec<String> = filtered_entries
        .into_iter()
        .map(|(ip, dom)| format!("{ip} {dom}"))
        .collect();

    let smart_section = if fetched_any {
        st.last_any_ok_epoch = now;
        st.active = !merged.is_empty();
        st.entries_count = merged.len();
        st.filtered_count = filtered_count;
        st.status_text = format_smart_hosts_active(&st);
        if merged.is_empty() {
            None
        } else {
            Some(merged.join("\r\n"))
        }
    } else if should_disable_smart_hosts(now, st.last_any_ok_epoch) {
        st.active = false;
        st.entries_count = 0;
        st.filtered_count = 0;
        st.status_text = crate::i18n::tr(
            "Отключён (источники недоступны >3 дн.)",
            "Disabled (sources unreachable >3d)",
        )
        .to_string();
        None
    } else {
        st.status_text = crate::i18n::tr(
            "Источники временно недоступны (кэш)",
            "Sources temporarily unreachable (cached)",
        )
        .to_string();
        // Keep existing SmartHosts section until 3-day threshold expires, while applying YouTubeThrottle.
        let yt_section = build_youtube_section(root, youtube_throttle_enabled, &mut st);
        match apply_youtube_section_only(yt_section.as_deref()) {
            Ok(unmanaged_yt) => {
                annotate_unmanaged_youtube(&mut st, youtube_throttle_enabled, unmanaged_yt);
            }
            Err(err) => {
                mark_youtube_apply_error(&mut st, &err);
            }
        }
        save_state(root, &st);
        return st;
    };

    let yt_section = build_youtube_section(root, youtube_throttle_enabled, &mut st);

    match apply_hosts_sections(smart_section.as_deref(), yt_section.as_deref()) {
        Ok(unmanaged_yt) => {
            annotate_unmanaged_youtube(&mut st, youtube_throttle_enabled, unmanaged_yt);
        }
        Err(err) => {
            st.status_text = if crate::i18n::is_en() {
                format!("hosts error: {err}")
            } else {
                format!("Ошибка hosts: {err}")
            };
            mark_youtube_apply_error(&mut st, &err);
        }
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
        st.youtube_status_text = crate::i18n::tr("Выключен", "Disabled").to_string();
        return None;
    }
    let nodes = load_youtube_bad_nodes(root);
    st.youtube_throttle_active = !nodes.is_empty();
    st.youtube_blocked_count = nodes.len();
    if nodes.is_empty() {
        st.youtube_status_text = crate::i18n::tr(
            "Включён (0 валидных нод в списке)",
            "Enabled (0 valid nodes in list)",
        )
        .to_string();
        None
    } else {
        st.youtube_status_text = if crate::i18n::is_en() {
            format!("Active ({} nodes → 127.0.0.2)", nodes.len())
        } else {
            format!("Активен ({} нод → 127.0.0.2)", nodes.len())
        };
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

    #[test]
    fn filter_hosts_entries_excludes_domains_and_subdomains() {
        let entries = vec![
            ("1.1.1.1".into(), "spotify.com".into()),
            ("1.1.1.1".into(), "open.spotify.com".into()),
            ("1.1.1.1".into(), "notspotify.com".into()),
            ("2.2.2.2".into(), "chatgpt.com".into()),
        ];
        let excl = vec!["spotify.com".into()];
        let (kept, filtered) = filter_hosts_entries(entries, &excl);
        assert_eq!(filtered, 2);
        assert_eq!(kept.len(), 2);
        assert!(kept.iter().any(|(_, d)| d == "notspotify.com"));
        assert!(kept.iter().any(|(_, d)| d == "chatgpt.com"));
    }

    #[test]
    fn disabling_smart_hosts_preserves_youtube_throttle_and_user_lines() {
        let orig = "\
127.0.0.1 localhost\r\n\
192.168.1.5 my.nas\r\n\r\n\
# >>> zapret-lite SmartHosts >>>\r\n\
1.2.3.4 chatgpt.com\r\n\
# <<< zapret-lite SmartHosts <<<\r\n\r\n\
# >>> zapret-lite YouTubeThrottle >>>\r\n\
127.0.0.2 rr1.googlevideo.com\r\n\
# <<< zapret-lite YouTubeThrottle <<<\r\n";

        let after_smart_removed = upsert_hosts_section(orig, SMART_START, SMART_END, None);
        assert!(!after_smart_removed.contains(SMART_START));
        assert!(!after_smart_removed.contains("chatgpt.com"));
        assert!(after_smart_removed.contains(YT_START));
        assert!(after_smart_removed.contains("rr1.googlevideo.com"));
        assert!(after_smart_removed.contains("192.168.1.5 my.nas"));
    }

    #[test]
    fn detect_external_hosts_conflicts_finds_only_unmanaged_active_entries() {
        let hosts = "\
# 217.60.179.6 commented.spotify.com
127.0.0.1 localhost
217.60.179.6 open.spotify.com api.spotify.com
217.60.179.6 encore.scdn.co # inline comment
217.60.179.6 notspotify.com

# >>> zapret-lite SmartHosts >>>
10.0.0.1 spclient.wg.spotify.com
# <<< zapret-lite SmartHosts <<<

# >>> zapret-lite YouTubeThrottle >>>
127.0.0.2 rr1.googlevideo.com
# <<< zapret-lite YouTubeThrottle <<<
";
        let watched = vec!["spotify.com".into(), "scdn.co".into()];
        let found = detect_external_hosts_conflicts(hosts, &watched);
        assert_eq!(
            found,
            vec![
                "217.60.179.6 open.spotify.com",
                "217.60.179.6 api.spotify.com",
                "217.60.179.6 encore.scdn.co",
            ]
        );
    }

    #[test]
    fn googlevideo_node_host_validation() {
        assert!(is_googlevideo_node_host("rr1---sn-gvnuxaxjvh-n8ml.googlevideo.com"));
        assert!(is_googlevideo_node_host("RR20---SN-4g5e6nze.googlevideo.com"));
        assert!(is_googlevideo_node_host("rr123---sn-a5mlrn7z.googlevideo.com"));

        assert!(!is_googlevideo_node_host("google.com"));
        assert!(!is_googlevideo_node_host("youtube.com"));
        assert!(!is_googlevideo_node_host("evil.googlevideo.com"));
        assert!(!is_googlevideo_node_host("rr---sn-abc.googlevideo.com"));
        assert!(!is_googlevideo_node_host("rr1a---sn-abc.googlevideo.com"));
        assert!(!is_googlevideo_node_host("rr1---sn-.googlevideo.com"));
        assert!(!is_googlevideo_node_host("rr1---sn--abc.googlevideo.com"));
        assert!(!is_googlevideo_node_host("rr1---sn-a.b.googlevideo.com"));
        assert!(!is_googlevideo_node_host("rr1---sn-abc.googlevideo.com.evil.com"));
    }

    #[test]
    fn parse_youtube_bad_nodes_filters_invalid_and_dedupes() {
        let raw = "\
# comment
rr1---sn-gvnuxaxjvh-n8ml.googlevideo.com # inline
RR1---sn-gvnuxaxjvh-n8ml.googlevideo.com
rr2---sn-gvnuxaxjvh-n8ml.googlevideo.com
youtube.com
google.com
rr---sn-bad.googlevideo.com
";
        let nodes = parse_youtube_bad_nodes(raw);
        assert_eq!(
            nodes,
            vec![
                "rr1---sn-gvnuxaxjvh-n8ml.googlevideo.com",
                "rr2---sn-gvnuxaxjvh-n8ml.googlevideo.com",
            ]
        );
    }

    #[test]
    fn decode_hosts_bytes_handles_utf8_and_cp1251() {
        assert_eq!(decode_hosts_bytes("127.0.0.1 localhost # тест".as_bytes()), "127.0.0.1 localhost # тест");
        // "# Привет" in Windows-1251
        let cp1251 = b"# \xcf\xf0\xe8\xe2\xe5\xf2\r\n127.0.0.1 localhost";
        assert_eq!(decode_hosts_bytes(cp1251), "# Привет\r\n127.0.0.1 localhost");
    }

    #[test]
    fn apply_youtube_section_only_preserves_smart_hosts_and_user_lines() {
        let dir = std::env::temp_dir().join(format!(
            "zapret_lite_hosts_test_{}_{}",
            std::process::id(),
            now_epoch()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let hosts_path = dir.join("hosts");
        let initial = "\
127.0.0.1 localhost\r\n\
# >>> zapret-lite SmartHosts >>>\r\n\
1.2.3.4 chatgpt.com\r\n\
# <<< zapret-lite SmartHosts <<<\r\n";
        fs::write(&hosts_path, initial).unwrap();

        let (changed1, _) =
            apply_youtube_section_only_to(&hosts_path, Some("127.0.0.2 rr1---sn-test.googlevideo.com"))
                .unwrap();
        assert!(changed1);
        let after1 = fs::read_to_string(&hosts_path).unwrap();
        assert!(after1.contains("1.2.3.4 chatgpt.com"));
        assert!(after1.contains("127.0.0.2 rr1---sn-test.googlevideo.com"));
        assert!(hosts_path.with_extension("zapret-lite.bak").exists());

        let (changed2, _) =
            apply_youtube_section_only_to(&hosts_path, Some("127.0.0.2 rr1---sn-test.googlevideo.com"))
                .unwrap();
        assert!(!changed2);

        let (changed3, _) = apply_youtube_section_only_to(&hosts_path, None).unwrap();
        assert!(changed3);
        let after3 = fs::read_to_string(&hosts_path).unwrap();
        assert!(after3.contains("1.2.3.4 chatgpt.com"));
        assert!(!after3.contains(YT_START));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_unmanaged_googlevideo_blocks_finds_legacy_section() {
        let hosts = "\
# 127.0.0.2 rr9---sn-commented.googlevideo.com
# >>> ZAPRET2-GUI SMART HOSTS >>>
0.0.0.0 yango-ads.com
127.0.0.2 rr1---sn-gvnuxaxjvh-n8ml.googlevideo.com
127.0.0.2 rr2---sn-gvnuxaxjvh-n8ml.googlevideo.com
# <<< ZAPRET2-GUI SMART HOSTS <<<
# >>> zapret-lite YouTubeThrottle >>>
127.0.0.2 rr1---sn-gvnuxaxjvh-n8ml.googlevideo.com
127.0.0.2 rr3---sn-gvnuxaxjvh-n8ml.googlevideo.com
# <<< zapret-lite YouTubeThrottle <<<
";
        assert_eq!(detect_unmanaged_googlevideo_blocks(hosts), 2);
    }

    #[test]
    fn format_proxy_youtube_throttle_warning_cases() {
        assert!(format_proxy_youtube_throttle_warning(false, "127.0.0.1:10809", true).is_none());
        assert!(format_proxy_youtube_throttle_warning(true, "   ", true).is_none());
        assert!(format_proxy_youtube_throttle_warning(true, "127.0.0.1:10809", false).is_none());
        let w = format_proxy_youtube_throttle_warning(true, "127.0.0.1:10809", true).unwrap();
        assert!(w.contains("127.0.0.1:10809"));
        assert!(w.contains("127.0.0.2"));
        assert!(detect_system_proxy_youtube_warning(false).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn read_hkcu_proxy_matches_system_setting() {
        // Real WinINET registry read; verifies RegGetValueW succeeds without crashing.
        let res = read_hkcu_internet_settings_proxy();
        assert!(res.is_some());
        if let Some((true, srv)) = res {
            let w = detect_system_proxy_youtube_warning(true);
            assert_eq!(w.is_some(), !srv.trim().is_empty());
        }
    }
}
