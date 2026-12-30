use crate::config::UpdateChannel;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const CURRENT_RELEASE_NOTES_RU: &str = "\
## Что нового в zapret-lite v1.9.0

- **Простой режим для новичков:** новые установки открываются в упрощённом режиме с двумя вкладками (`Главное` и `Настройки`), крупной кнопкой включения и понятной проверкой YouTube, Discord и Telegram.
- **Мгновенный переключатель «Простой» / «Расширенный»:** меняет интерфейс без перезапуска обхода; существующие настройки сохраняют `Расширенный` режим.
- **Светлая, тёмная и системная темы + языки RU / EN:** переключение оформления и языка с адаптированными иконками окна и трея.
- **Особые настройки:** в обоих режимах появился свёрнутый раздел для редких функций с пояснением, когда они нужны (`Spotify → Discord` и автозапоминание проблемных сайтов). Фильтрация по программам остаётся отдельной карточкой в расширенном режиме.
- **Выбор дополнений и удобный установщик:** опциональный модуль `Spotify RPC` с проверкой SHA-256, выбор `YouTubeThrottle` и `SmartHosts`, двухэтапное закрытие запущенного `zapret` и автоматическая очистка дублирующих ярлыков.
- **Управление предупреждениями и автообновлением:** предупреждения можно скрывать и возвращать, а автопроверку обновлений при запуске можно выключить (ручная проверка и установка работают всегда).
- **Исправления YouTube и списков:** строгая проверка `youtube-bad-nodes.txt`, чтение `hosts` в `cp1251`, атомарная запись со сбросом DNS, автосоздание недостающих пользовательских списков и удаление `X` из проверок.

---

> **AI-Assisted / Vibe-Coded Project**
> Основано на [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) и [bol-van/zapret2](https://github.com/bol-van/zapret2).
";

pub const CURRENT_RELEASE_NOTES_EN: &str = "\
## What's new in zapret-lite v1.9.0

- **Simple mode for beginners:** fresh installs start in a streamlined two-tab UI (`Home` and `Settings`) with a large toggle button and clear YouTube, Discord, and Telegram checks.
- **Instant Simple / Advanced switcher:** changes the interface without restarting bypass; existing installs keep `Advanced` mode.
- **Light, Dark, and System themes + RU / EN localization:** live switching with matching light/dark window and tray icons.
- **Special settings:** both modes include a collapsed section for niche options explaining when they are needed (`Spotify → Discord` and auto-list learning). Per-app filtering remains its own card in Advanced mode.
- **Optional add-ons and improved installer:** optional `Spotify RPC` add-on with SHA-256 verification, toggles for `YouTubeThrottle` and `SmartHosts`, two-step closing of running `zapret`, and automatic cleanup of duplicate shortcuts.
- **Dismissable warnings & update check toggle:** hide and restore warnings easily, and disable automatic startup update checks (manual check and install stay available).
- **YouTube & list fixes:** strict `youtube-bad-nodes.txt` validation, `cp1251` `hosts` decoding, atomic writes with DNS flush, auto-creation of missing user list files, and removal of `X` from probes.

---

> **AI-Assisted / Vibe-Coded Project**
> Based on [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) and [bol-van/zapret2](https://github.com/bol-van/zapret2).
";

pub fn current_release_notes() -> &'static str {
    if crate::i18n::is_en() {
        CURRENT_RELEASE_NOTES_EN
    } else {
        CURRENT_RELEASE_NOTES_RU
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct WhatsNewState {
    pub last_seen_version: String,
    pub pending_tag: String,
    pub pending_notes: String,
    pub pending_url: String,
}

pub fn whats_new_state_path(root: &Path) -> PathBuf {
    root.join("configs").join("whats_new_state.json")
}

pub fn load_whats_new_state(root: &Path) -> WhatsNewState {
    fs::read_to_string(whats_new_state_path(root))
        .ok()
        .and_then(|s| serde_json::from_str::<WhatsNewState>(s.trim_start_matches('\u{FEFF}')).ok())
        .unwrap_or_default()
}

fn write_whats_new_state(root: &Path, state: &WhatsNewState) {
    let path = whats_new_state_path(root);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, format!("{json}\n")).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

pub fn save_pending_whats_new(root: &Path, tag: &str, notes: &str, url: &str) {
    let mut state = load_whats_new_state(root);
    state.pending_tag = tag.trim().to_string();
    state.pending_notes = notes.trim().to_string();
    state.pending_url = url.trim().to_string();
    write_whats_new_state(root, &state);
}

pub fn mark_whats_new_seen(root: &Path, current_version: &str) {
    let state = WhatsNewState {
        last_seen_version: current_version.trim().to_string(),
        pending_tag: String::new(),
        pending_notes: String::new(),
        pending_url: String::new(),
    };
    write_whats_new_state(root, &state);
}

/// Returns `Some((tag, notes, release_url))` when the post-update changelog popup should open.
pub fn resolve_whats_new(
    state: &WhatsNewState,
    launched_with_updated_flag: bool,
    current_version: &str,
) -> Option<(String, String, String)> {
    let has_pending = !state.pending_notes.trim().is_empty();
    let version_changed = !state.last_seen_version.trim().is_empty()
        && state.last_seen_version.trim() != current_version;
    if !launched_with_updated_flag && !has_pending && !version_changed {
        return None;
    }
    let tag = if !state.pending_tag.trim().is_empty() {
        state.pending_tag.trim().to_string()
    } else {
        format!("v{current_version}-lite")
    };
    let notes = if has_pending {
        state.pending_notes.trim().to_string()
    } else {
        current_release_notes().to_string()
    };
    let url = if !state.pending_url.trim().is_empty() {
        state.pending_url.trim().to_string()
    } else {
        format!("https://github.com/TheNoise223/zapret-lite/releases/tag/{tag}")
    };
    Some((tag, notes, url))
}
pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/TheNoise223/zapret-lite/releases/latest";
pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/TheNoise223/zapret-lite/releases?per_page=20";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_tag: String,
    pub is_update_available: bool,
    pub is_prerelease: bool,
    pub channel: UpdateChannel,
    pub download_url: Option<String>,
    pub release_url: String,
    pub release_notes: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    core: (u64, u64, u64),
    prerelease: Vec<String>,
}

fn parse_version(raw: &str) -> Option<ParsedVersion> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let without_build = trimmed.split('+').next()?;
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let mut parts = core_str.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let prerelease = pre_str
        .map(|p| {
            p.split(['.', '-'])
                .filter(|seg| !seg.is_empty() && !seg.eq_ignore_ascii_case("lite"))
                .map(|seg| seg.to_ascii_lowercase())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(ParsedVersion {
        core: (major, minor, patch),
        prerelease,
    })
}

fn cmp_prerelease_ident(a: &str, b: &str) -> Ordering {
    match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb),
        (Ok(_), Err(_)) => Ordering::Less,
        (Err(_), Ok(_)) => Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

impl Ord for ParsedVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core.cmp(&other.core).then_with(|| {
            match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.prerelease.iter().zip(other.prerelease.iter()) {
                        let ord = cmp_prerelease_ident(a, b);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                    self.prerelease.len().cmp(&other.prerelease.len())
                }
            }
        })
    }
}

impl PartialOrd for ParsedVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Parses a version string like "v1.7.0-lite" or "0.1.0" into (major, minor, patch).
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    parse_version(raw).map(|v| v.core)
}

/// Returns true when `latest_tag` represents a strictly newer version than `current`.
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    match (parse_version(current), parse_version(latest_tag)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

fn select_release_for_channel(
    releases: Vec<GithubRelease>,
    channel: UpdateChannel,
) -> Option<GithubRelease> {
    let candidates: Vec<GithubRelease> = releases
        .into_iter()
        .filter(|r| !r.draft && (channel == UpdateChannel::Beta || !r.prerelease))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let mut best_idx = 0usize;
    let mut best_ver = parse_version(&candidates[0].tag_name);
    for (idx, rel) in candidates.iter().enumerate().skip(1) {
        let ver = parse_version(&rel.tag_name);
        if match (&best_ver, &ver) {
            (Some(b), Some(v)) => v > b,
            (None, Some(_)) => true,
            _ => false,
        } {
            best_idx = idx;
            best_ver = ver;
        }
    }
    candidates.into_iter().nth(best_idx)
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

pub fn check_for_update(channel: UpdateChannel) -> Result<UpdateInfo, String> {
    let agent = build_http_agent(12);
    let url = match channel {
        UpdateChannel::Stable => GITHUB_LATEST_RELEASE_API,
        UpdateChannel::Beta => GITHUB_RELEASES_API,
    };

    let resp = agent
        .get(url)
        .set("User-Agent", &format!("zapret-lite/{CURRENT_VERSION}"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| {
            if crate::i18n::is_en() {
                format!("Failed to check GitHub updates: {e}")
            } else {
                format!("Не удалось проверить обновления на GitHub: {e}")
            }
        })?;

    let body = resp.into_string().map_err(|e| {
        if crate::i18n::is_en() {
            format!("Failed to read GitHub API response: {e}")
        } else {
            format!("Ошибка чтения ответа GitHub API: {e}")
        }
    })?;

    let rel: GithubRelease = match channel {
        UpdateChannel::Stable => serde_json::from_str(&body).map_err(|e| {
            if crate::i18n::is_en() {
                format!("Invalid JSON from GitHub Releases: {e}")
            } else {
                format!("Некорректный JSON от GitHub Releases: {e}")
            }
        })?,
        UpdateChannel::Beta => {
            let releases: Vec<GithubRelease> = serde_json::from_str(&body).map_err(|e| {
                if crate::i18n::is_en() {
                    format!("Invalid JSON from GitHub Releases: {e}")
                } else {
                    format!("Некорректный JSON от GitHub Releases: {e}")
                }
            })?;
            select_release_for_channel(releases, channel).ok_or_else(|| {
                crate::i18n::tr(
                    "На GitHub пока нет подходящих релизов",
                    "No matching releases found on GitHub yet",
                )
                .to_string()
            })?
        }
    };

    let download_url = rel
        .assets
        .into_iter()
        .find(|a| a.name.eq_ignore_ascii_case("zapret-lite-setup.exe"))
        .map(|a| a.browser_download_url);

    let is_update_available = is_newer_version(CURRENT_VERSION, &rel.tag_name);

    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_string(),
        latest_tag: rel.tag_name,
        is_update_available,
        is_prerelease: rel.prerelease,
        channel,
        download_url,
        release_url: rel.html_url,
        release_notes: rel.body,
    })
}

/// Downloads `zapret-lite-setup.exe` into `%TEMP%`, verifies PE header (`MZ`),
/// and launches it so the installer can replace binaries and restart the service.
pub fn download_and_launch_installer(download_url: &str) -> Result<PathBuf, String> {
    let agent = build_http_agent(120);

    let resp = agent
        .get(download_url)
        .set("User-Agent", &format!("zapret-lite/{CURRENT_VERSION}"))
        .call()
        .map_err(|e| {
            if crate::i18n::is_en() {
                format!("Failed to download installer: {e}")
            } else {
                format!("Ошибка скачивания установщика: {e}")
            }
        })?;

    let out_path = std::env::temp_dir().join("zapret-lite-update-setup.exe");
    let mut file = fs::File::create(&out_path).map_err(|e| {
        if crate::i18n::is_en() {
            format!("Failed to create {}: {e}", out_path.display())
        } else {
            format!("Не удалось создать {}: {e}", out_path.display())
        }
    })?;
    let total = std::io::copy(&mut resp.into_reader(), &mut file).map_err(|e| {
        let _ = fs::remove_file(&out_path);
        if crate::i18n::is_en() {
            format!("Failed to download installer file: {e}")
        } else {
            format!("Ошибка загрузки файла установщика: {e}")
        }
    })?;
    drop(file);

    let mut magic = [0u8; 2];
    let magic_ok = fs::File::open(&out_path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic))
        .is_ok()
        && &magic == b"MZ";

    if total < 512 * 1024 || !magic_ok {
        let _ = fs::remove_file(&out_path);
        return Err(if crate::i18n::is_en() {
            format!("Downloaded file is not a valid Windows installer ({total} bytes)")
        } else {
            format!(
                "Скачанный файл не похож на валидный установщик Windows ({total} байт)"
            )
        });
    }

    Command::new(&out_path)
        .arg("--update")
        .arg("--extract-to")
        .arg(crate::config::resolve_app_root())
        .spawn()
        .map_err(|e| {
            if crate::i18n::is_en() {
                format!("Failed to launch installer {}: {e}", out_path.display())
            } else {
                format!("Не удалось запустить установщик {}: {e}", out_path.display())
            }
        })?;

    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_prerelease_and_lite_suffix() {
        assert_eq!(parse_semver_tuple("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver_tuple("v0.1.0-lite"), Some((0, 1, 0)));
        assert_eq!(parse_semver_tuple("v1.7.0-lite"), Some((1, 7, 0)));
        assert!(!is_newer_version("0.1.0", "v0.1.0-lite"));
        assert!(is_newer_version("0.1.0", "v1.7.0-lite"));
        assert!(is_newer_version("1.7.0", "v1.7.1-lite"));
        assert!(!is_newer_version("1.7.0", "v1.6.9-lite"));
        assert!(is_newer_version("1.8.1", "v1.8.2-beta.1-lite"));
        assert!(is_newer_version("1.8.2-beta.1", "v1.8.2-beta.2-lite"));
        assert!(is_newer_version("1.8.2-beta.2", "v1.8.2-beta.10-lite"));
        assert!(is_newer_version("1.8.2-beta.1", "v1.8.2-lite"));
        assert!(!is_newer_version("1.8.1", "v1.8.1-beta.1-lite"));
    }

    #[test]
    fn select_release_respects_channel_and_skips_drafts() {
        let mk = |tag: &str, draft: bool, prerelease: bool| GithubRelease {
            tag_name: tag.to_string(),
            html_url: format!("https://example.com/{tag}"),
            draft,
            prerelease,
            body: String::new(),
            assets: Vec::new(),
        };
        let releases = vec![
            mk("v2.0.0-draft", true, false),
            mk("v1.9.0-beta.1-lite", false, true),
            mk("v1.8.1-lite", false, false),
            mk("v1.9.0-beta.2-lite", false, true),
        ];

        let stable = select_release_for_channel(releases.clone(), UpdateChannel::Stable)
            .expect("stable release should be selected");
        assert_eq!(stable.tag_name, "v1.8.1-lite");

        let beta = select_release_for_channel(releases, UpdateChannel::Beta)
            .expect("beta release should be selected");
        assert_eq!(beta.tag_name, "v1.9.0-beta.2-lite");
    }

    #[test]
    fn real_github_latest_release_check() {
        let info = check_for_update(UpdateChannel::Stable)
            .expect("GitHub latest release API should be reachable");
        assert_eq!(info.channel, UpdateChannel::Stable);
        assert!(
            !info.latest_tag.is_empty(),
            "latest_tag should not be empty"
        );
        assert!(
            info.download_url
                .as_deref()
                .map(|u| u.ends_with("zapret-lite-setup.exe"))
                .unwrap_or(false),
            "Expected zapret-lite-setup.exe asset in latest release, got {:?}",
            info.download_url
        );
    }

    #[test]
    fn whats_new_triggers_on_update_and_skips_fresh_install() {
        let dir = std::env::temp_dir().join(format!("zl_whats_new_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let fresh = load_whats_new_state(&dir);
        assert!(resolve_whats_new(&fresh, false, "1.9.0").is_none());

        let (tag, notes, url) = resolve_whats_new(&fresh, true, "1.9.0").unwrap();
        assert_eq!(tag, "v1.9.0-lite");
        assert!(notes.contains("zapret-lite v1.9.0"));
        assert!(url.ends_with("/v1.9.0-lite"));

        save_pending_whats_new(&dir, "v1.9.1-lite", "## Test notes", "https://example.com/r");
        let pending = load_whats_new_state(&dir);
        let (pt, pn, pu) = resolve_whats_new(&pending, false, "1.9.1").unwrap();
        assert_eq!((pt.as_str(), pn.as_str(), pu.as_str()), ("v1.9.1-lite", "## Test notes", "https://example.com/r"));

        mark_whats_new_seen(&dir, "1.9.1");
        let seen = load_whats_new_state(&dir);
        assert!(resolve_whats_new(&seen, false, "1.9.1").is_none());
        assert!(resolve_whats_new(&seen, false, "1.9.2").is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
