use crate::config::UpdateChannel;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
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
}
