use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/TheNoise223/zapret-lite/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_tag: String,
    pub is_update_available: bool,
    pub download_url: Option<String>,
    pub release_url: String,
    pub release_notes: String,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

/// Parses a version string like "v1.7.0-lite" or "0.1.0" into (major, minor, patch).
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns true when `latest_tag` represents a strictly newer version than `current`.
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest_tag)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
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

pub fn check_for_update() -> Result<UpdateInfo, String> {
    let agent = build_http_agent(12);

    let resp = agent
        .get(GITHUB_LATEST_RELEASE_API)
        .set("User-Agent", &format!("zapret-lite/{CURRENT_VERSION}"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Не удалось проверить обновления на GitHub: {e}"))?;

    let body = resp
        .into_string()
        .map_err(|e| format!("Ошибка чтения ответа GitHub API: {e}"))?;

    let rel: GithubRelease = serde_json::from_str(&body)
        .map_err(|e| format!("Некорректный JSON от GitHub Releases: {e}"))?;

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
        .map_err(|e| format!("Ошибка скачивания установщика: {e}"))?;

    let mut bytes = Vec::new();
    resp.into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Ошибка загрузки файла установщика: {e}"))?;

    if bytes.len() < 512 * 1024 || !bytes.starts_with(b"MZ") {
        return Err(format!(
            "Скачанный файл не похож на валидный установщик Windows ({} байт)",
            bytes.len()
        ));
    }

    let out_path = std::env::temp_dir().join("zapret-lite-update-setup.exe");
    fs::write(&out_path, &bytes)
        .map_err(|e| format!("Не удалось сохранить установщик в {}: {e}", out_path.display()))?;

    Command::new(&out_path)
        .spawn()
        .map_err(|e| format!("Не удалось запустить установщик {}: {e}", out_path.display()))?;

    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_lite_suffix() {
        assert_eq!(parse_semver_tuple("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver_tuple("v0.1.0-lite"), Some((0, 1, 0)));
        assert_eq!(parse_semver_tuple("v1.7.0-lite"), Some((1, 7, 0)));
        assert!(!is_newer_version("0.1.0", "v0.1.0-lite"));
        assert!(is_newer_version("0.1.0", "v1.7.0-lite"));
        assert!(is_newer_version("1.7.0", "v1.7.1-lite"));
        assert!(!is_newer_version("1.7.0", "v1.6.9-lite"));
    }

    #[test]
    fn real_github_latest_release_check() {
        let info = check_for_update().expect("GitHub latest release API should be reachable");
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
