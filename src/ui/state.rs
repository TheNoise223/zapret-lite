use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use zapret_lite::i18n::{tr, LangMode};

pub const DEFAULT_WIDTH: f32 = 920.0;
pub const DEFAULT_HEIGHT: f32 = 620.0;
pub const MIN_WIDTH: f32 = 680.0;
pub const MIN_HEIGHT: f32 = 440.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => tr("Системная", "System"),
            ThemeMode::Light => tr("Светлая", "Light"),
            ThemeMode::Dark => tr("Тёмная", "Dark"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub theme_mode: ThemeMode,
    pub lang_mode: LangMode,
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub maximized: bool,
    pub dismissed_hosts_warnings_key: Option<String>,
    pub dismissed_proxy_server: Option<String>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            lang_mode: LangMode::System,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            x: None,
            y: None,
            maximized: false,
            dismissed_hosts_warnings_key: None,
            dismissed_proxy_server: None,
        }
    }
}

/// Stable language-independent key for `external_hosts_warnings`.
pub fn hosts_warnings_key(warnings: &[String]) -> String {
    warnings.join("\n")
}

/// Extracts the proxy endpoint (`host:port`) from a localized system proxy warning string
/// so dismissing it stays valid across RU/EN switches and clears if the proxy changes.
pub fn proxy_warning_key(warning: &str) -> String {
    if let (Some(l), Some(r)) = (warning.find('('), warning.find(')')) {
        if l < r {
            return warning[l + 1..r].trim().to_string();
        }
    }
    warning.trim().to_string()
}

impl UiState {
    pub fn normalized(mut self) -> Self {
        if !self.width.is_finite() || self.width < MIN_WIDTH {
            self.width = DEFAULT_WIDTH;
        }
        if !self.height.is_finite() || self.height < MIN_HEIGHT {
            self.height = DEFAULT_HEIGHT;
        }
        self.width = self.width.clamp(MIN_WIDTH, 3840.0);
        self.height = self.height.clamp(MIN_HEIGHT, 2160.0);
        match (self.x, self.y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => {
                // Reject obviously off-screen negative/huge coords (e.g., unplugged monitor).
                if x < -120.0 || y < -120.0 || x > 7680.0 || y > 4320.0 {
                    self.x = None;
                    self.y = None;
                }
            }
            _ => {
                self.x = None;
                self.y = None;
            }
        }
        self
    }
}

pub fn ui_state_path(root: &Path) -> PathBuf {
    root.join("configs").join("ui_state.json")
}

pub fn load_ui_state(root: &Path) -> UiState {
    let path = ui_state_path(root);
    let Ok(raw) = fs::read_to_string(path) else {
        return UiState::default();
    };
    serde_json::from_str::<UiState>(raw.trim_start_matches('\u{FEFF}'))
        .map(UiState::normalized)
        .unwrap_or_default()
}

pub fn save_ui_state(root: &Path, state: &UiState) -> Result<(), String> {
    let path = ui_state_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create configs dir: {e}"))?;
    }
    let norm = state.clone().normalized();
    let json = serde_json::to_string_pretty(&norm).map_err(|e| format!("serialize ui_state: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{json}\n").as_bytes())
        .map_err(|e| format!("write temp ui_state: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("replace ui_state: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_theme_is_system_and_corrupt_json_falls_back() {
        let def = UiState::default();
        assert_eq!(def.theme_mode, ThemeMode::System);
        let dir = std::env::temp_dir().join(format!("zl_ui_state_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("configs")).unwrap();
        fs::write(ui_state_path(&dir), "{broken").unwrap();
        assert_eq!(load_ui_state(&dir), UiState::default());

        let mut st = UiState {
            theme_mode: ThemeMode::Light,
            lang_mode: LangMode::En,
            width: 300.0, // below min
            height: 700.0,
            x: Some(-500.0), // off-screen
            y: Some(50.0),
            maximized: true,
            dismissed_hosts_warnings_key: None,
            dismissed_proxy_server: Some("127.0.0.1:10809".into()),
        };
        st = st.normalized();
        assert_eq!(st.width, DEFAULT_WIDTH);
        assert_eq!(st.x, None);
        assert_eq!(st.y, None);
        save_ui_state(&dir, &st).unwrap();
        let loaded = load_ui_state(&dir);
        assert_eq!(loaded.theme_mode, ThemeMode::Light);
        assert_eq!(loaded.lang_mode, LangMode::En);
        assert_eq!(loaded.height, 700.0);
        assert!(loaded.maximized);
        let _ = fs::remove_dir_all(&dir);
    }
}
