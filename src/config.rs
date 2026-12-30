use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SplitTunnelMode {
    Strict,
    #[default]
    DomainsOnly,
    Full,
    GameMode,
}

impl SplitTunnelMode {
    pub const ALL: [Self; 4] = [Self::Strict, Self::DomainsOnly, Self::Full, Self::GameMode];

    pub fn label(self) -> &'static str {
        match self {
            Self::Strict => crate::i18n::tr(
                "Строгий (YouTube + Discord)",
                "Strict (YouTube + Discord)",
            ),
            Self::DomainsOnly => crate::i18n::tr(
                "Только домены (рекомендуется)",
                "Domains only (recommended)",
            ),
            Self::Full => crate::i18n::tr(
                "Полный (домены + ipset-all)",
                "Full (domains + ipset-all)",
            ),
            Self::GameMode => crate::i18n::tr(
                "Игровой (Full + порты игр)",
                "Game Mode (Full + game ports)",
            ),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Strict => crate::i18n::tr("Строгий", "Strict"),
            Self::DomainsOnly => crate::i18n::tr("Только домены", "Domains only"),
            Self::Full => crate::i18n::tr("Полный", "Full"),
            Self::GameMode => crate::i18n::tr("Игровой", "Game Mode"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppSplitMode {
    #[default]
    All,
    ExcludeSelected,
    OnlySelected,
}

impl AppSplitMode {
    pub const ALL: [Self; 3] = [Self::All, Self::ExcludeSelected, Self::OnlySelected];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => crate::i18n::tr("Все программы", "All apps"),
            Self::ExcludeSelected => crate::i18n::tr("Кроме выбранных", "Exclude selected"),
            Self::OnlySelected => crate::i18n::tr("Только выбранные", "Only selected"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::All => crate::i18n::tr(
                "Обход DPI применяется ко всему трафику (дополнительный фильтр не запускается)",
                "DPI bypass applies to all traffic (no extra filter runs)",
            ),
            Self::ExcludeSelected => crate::i18n::tr(
                "Выбранные .exe (и программы из включённых пресетов) идут напрямую мимо winws",
                "Selected .exe files (and apps from enabled presets) bypass winws directly",
            ),
            Self::OnlySelected => crate::i18n::tr(
                "Обход DPI применяется только к выбранным .exe, остальной трафик идёт напрямую",
                "DPI bypass applies only to selected .exe files; all other traffic goes direct",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PresetOverride {
    #[serde(default)]
    pub exclude_winws: bool,
    #[serde(default)]
    pub exclude_smart_hosts: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

impl UpdateChannel {
    pub const ALL: [Self; 2] = [Self::Stable, Self::Beta];

    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => crate::i18n::tr("Стабильный (Stable)", "Stable"),
            Self::Beta => crate::i18n::tr("Бета (Pre-release)", "Beta (Pre-release)"),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Beta => "Beta",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeBlockId {
    Status,
    QuickStrategy,
    Probes,
    Updates,
    Telemetry,
    MiniLogs,
}

impl HomeBlockId {
    pub const ALL: [Self; 6] = [
        Self::Status,
        Self::QuickStrategy,
        Self::Probes,
        Self::Updates,
        Self::Telemetry,
        Self::MiniLogs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Status => crate::i18n::tr(
                "Статус и управление обходом",
                "Bypass status & controls",
            ),
            Self::QuickStrategy => crate::i18n::tr(
                "Быстрый выбор стратегии",
                "Quick strategy picker",
            ),
            Self::Probes => crate::i18n::tr("Проверка доступности", "Connectivity probes"),
            Self::Updates => crate::i18n::tr("Обновления приложения", "App updates"),
            Self::Telemetry => crate::i18n::tr("Техническая телеметрия", "Telemetry"),
            Self::MiniLogs => crate::i18n::tr("Мини-логи службы", "Service mini-logs"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeBlockConfig {
    pub id: HomeBlockId,
    pub visible: bool,
    pub compact: bool,
}

pub fn default_home_layout() -> Vec<HomeBlockConfig> {
    vec![
        HomeBlockConfig {
            id: HomeBlockId::Status,
            visible: true,
            compact: false,
        },
        HomeBlockConfig {
            id: HomeBlockId::QuickStrategy,
            visible: true,
            compact: true,
        },
        HomeBlockConfig {
            id: HomeBlockId::Probes,
            visible: true,
            compact: false,
        },
        HomeBlockConfig {
            id: HomeBlockId::Updates,
            visible: true,
            compact: true,
        },
        HomeBlockConfig {
            id: HomeBlockId::Telemetry,
            visible: true,
            compact: true,
        },
        HomeBlockConfig {
            id: HomeBlockId::MiniLogs,
            visible: false,
            compact: true,
        },
    ]
}

fn default_legacy_ui_mode() -> UiMode {
    UiMode::Advanced
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiMode {
    #[default]
    Simple,
    Advanced,
}

impl UiMode {
    pub const ALL: [Self; 2] = [Self::Simple, Self::Advanced];

    pub fn label(self) -> &'static str {
        match self {
            Self::Simple => crate::i18n::tr("Простой", "Simple"),
            Self::Advanced => crate::i18n::tr("Расширенный", "Advanced"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub split_tunnel_mode: SplitTunnelMode,
    pub game_filter_tcp: String,
    pub game_filter_udp: String,
    pub strategy_id: String,
    pub auto_start_bypass: bool,
    pub notifications_enabled: bool,
    pub watchdog_enabled: bool,
    pub watchdog_interval_minutes: u32,
    pub auto_hostlist_enabled: bool,
    pub youtube_throttle_enabled: bool,
    #[serde(default = "default_true")]
    pub smart_hosts_enabled: bool,
    #[serde(default)]
    pub exclusion_presets: BTreeMap<String, PresetOverride>,
    #[serde(default)]
    pub app_split_mode: AppSplitMode,
    #[serde(default)]
    pub app_split_apps: Vec<String>,
    pub spotify_rpc_enabled: bool,
    pub spotify_rpc_client_id: String,
    pub update_channel: UpdateChannel,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_legacy_ui_mode")]
    pub ui_mode: UiMode,
    #[serde(default = "default_home_layout")]
    pub home_layout: Vec<HomeBlockConfig>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            split_tunnel_mode: SplitTunnelMode::DomainsOnly,
            game_filter_tcp: "1024-65535".to_string(),
            game_filter_udp: "1024-65535".to_string(),
            strategy_id: "flowseal-alt".to_string(),
            auto_start_bypass: true,
            notifications_enabled: true,
            watchdog_enabled: true,
            watchdog_interval_minutes: 15,
            auto_hostlist_enabled: true,
            youtube_throttle_enabled: true,
            smart_hosts_enabled: true,
            exclusion_presets: BTreeMap::new(),
            app_split_mode: AppSplitMode::All,
            app_split_apps: Vec::new(),
            spotify_rpc_enabled: false,
            spotify_rpc_client_id: String::new(),
            update_channel: UpdateChannel::Stable,
            auto_check_updates: true,
            ui_mode: UiMode::Simple,
            home_layout: default_home_layout(),
        }
    }
}

impl Settings {
    pub fn normalized(mut self) -> Self {
        self.game_filter_tcp = sanitize_port_spec(&self.game_filter_tcp);
        self.game_filter_udp = sanitize_port_spec(&self.game_filter_udp);
        self.watchdog_interval_minutes = self.watchdog_interval_minutes.clamp(1, 1440);
        if self.strategy_id.trim().is_empty() {
            self.strategy_id = "flowseal-alt".to_string();
        }
        self.spotify_rpc_client_id = self
            .spotify_rpc_client_id
            .trim()
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        let mut normalized_layout = Vec::with_capacity(HomeBlockId::ALL.len());
        for item in self.home_layout.drain(..) {
            if !normalized_layout.iter().any(|x: &HomeBlockConfig| x.id == item.id) {
                normalized_layout.push(item);
            }
        }
        for def in default_home_layout() {
            if !normalized_layout.iter().any(|x| x.id == def.id) {
                normalized_layout.push(def);
            }
        }
        self.home_layout = normalized_layout;

        let mut normalized_apps: Vec<String> = Vec::with_capacity(self.app_split_apps.len());
        for raw in self.app_split_apps.drain(..) {
            let clean = raw.trim().replace('/', "\\").to_ascii_lowercase();
            if !clean.is_empty() && !normalized_apps.iter().any(|x| x == &clean) {
                normalized_apps.push(clean);
            }
        }
        self.app_split_apps = normalized_apps;
        self
    }

    pub fn normalized_for(mut self, root: &Path) -> Self {
        self = self.normalized();
        if crate::strategies::find_in(root, &self.strategy_id).is_none() {
            self.strategy_id = "flowseal-alt".to_string();
        }
        self
    }

    pub fn engine_affecting_diff(&self, other: &Self) -> bool {
        self.split_tunnel_mode != other.split_tunnel_mode
            || self.game_filter_tcp != other.game_filter_tcp
            || self.game_filter_udp != other.game_filter_udp
            || self.strategy_id != other.strategy_id
            || self.auto_hostlist_enabled != other.auto_hostlist_enabled
            || self.app_split_mode != other.app_split_mode
            || self.app_split_apps != other.app_split_apps
            || crate::exclusions::winws_presets_differ(self, other)
    }
}

/// Restricts user port specs to digits, commas, and hyphens (`1024-65535` or `80,443`).
pub fn sanitize_port_spec(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == ',' || *c == '-')
        .collect();
    let trimmed = cleaned.trim_matches(',').trim().to_string();
    if trimmed.is_empty() {
        return "1024-65535".to_string();
    }
    let valid_part = trimmed.split(',').all(|part| {
        if part.is_empty() {
            return false;
        }
        let mut bounds = part.split('-');
        match (bounds.next(), bounds.next(), bounds.next()) {
            (Some(a), None, None) => a.parse::<u16>().map_or(false, |n| n > 0),
            (Some(a), Some(b), None) => match (a.parse::<u16>(), b.parse::<u16>()) {
                (Ok(lo), Ok(hi)) => lo > 0 && lo <= hi,
                _ => false,
            },
            _ => false,
        }
    });
    if valid_part {
        trimmed
    } else {
        "1024-65535".to_string()
    }
}

/// Resolves project root containing `bin/winws.exe`.
/// Checks next to the executable first, then up two parents (for `target/release/`).
pub fn resolve_app_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("bin").join("winws.exe").is_file() {
                return dir.to_path_buf();
            }
            if let Some(parent) = dir.parent().and_then(Path::parent) {
                if parent.join("bin").join("winws.exe").is_file() {
                    return parent.to_path_buf();
                }
            }
            return dir.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn settings_path(root: &Path) -> PathBuf {
    root.join("configs").join("settings.json")
}

pub fn load_settings(root: &Path) -> Settings {
    let path = settings_path(root);
    let Ok(raw) = fs::read_to_string(&path) else {
        return Settings::default();
    };
    serde_json::from_str::<Settings>(raw.trim_start_matches('\u{FEFF}'))
        .map(|s| s.normalized_for(root))
        .unwrap_or_default()
}

/// Writes JSON atomically (temp file + rename) to prevent corruption on crash/power loss.
pub fn save_settings(root: &Path, settings: &Settings) -> Result<(), String> {
    let path = settings_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create configs dir: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(&settings.clone().normalized())
        .map_err(|e| format!("serialize settings: {e}"))?;
    fs::write(&tmp, format!("{json}\n")).map_err(|e| format!("write temp settings: {e}"))?;
    // On Windows rename fails if destination exists on older APIs, std::fs::rename uses
    // MoveFileExW(MOVEFILE_REPLACE_EXISTING) in Rust 1.80+, so atomic replace works directly.
    fs::rename(&tmp, &path).map_err(|e| format!("replace settings.json: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_port_spec_handles_valid_and_invalid() {
        assert_eq!(sanitize_port_spec("1024-65535"), "1024-65535");
        assert_eq!(sanitize_port_spec("80, 443, 8000-9000"), "80,443,8000-9000");
        assert_eq!(sanitize_port_spec("9000-1000"), "1024-65535");
        assert_eq!(sanitize_port_spec("abc;rm"), "1024-65535");
        assert_eq!(sanitize_port_spec("70000"), "1024-65535");
        assert_eq!(sanitize_port_spec(""), "1024-65535");
    }

    #[test]
    fn settings_roundtrip_atomic() {
        let dir = std::env::temp_dir().join(format!("zapret_lite_cfg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let s = Settings {
            strategy_id: "flowseal-alt11".into(),
            watchdog_interval_minutes: 9999,
            game_filter_tcp: "bad".into(),
            ..Settings::default()
        };
        save_settings(&dir, &s).unwrap();
        let loaded = load_settings(&dir);
        assert_eq!(loaded.strategy_id, "flowseal-alt11");
        assert_eq!(loaded.watchdog_interval_minutes, 1440);
        assert_eq!(loaded.game_filter_tcp, "1024-65535");
        assert_eq!(loaded.update_channel, UpdateChannel::Stable);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_settings_get_default_update_channel_and_updates_block() {
        let raw = r#"{
            "strategy_id": "flowseal-alt",
            "home_layout": [
                { "id": "status", "visible": true, "compact": false },
                { "id": "probes", "visible": true, "compact": false }
            ]
        }"#;
        let loaded = serde_json::from_str::<Settings>(raw).unwrap().normalized();
        assert_eq!(loaded.update_channel, UpdateChannel::Stable);
        assert!(loaded
            .home_layout
            .iter()
            .any(|b| b.id == HomeBlockId::Updates && b.visible));
        assert_eq!(loaded.home_layout.len(), HomeBlockId::ALL.len());

        let mut beta = loaded.clone();
        beta.update_channel = UpdateChannel::Beta;
        assert!(!loaded.engine_affecting_diff(&beta));
    }

    #[test]
    fn domains_only_default_preserves_existing_full_and_handles_presets() {
        // Fresh default uses DomainsOnly and SmartHosts enabled
        let def = Settings::default();
        assert_eq!(def.split_tunnel_mode, SplitTunnelMode::DomainsOnly);
        assert!(def.smart_hosts_enabled);

        // Existing saved settings with explicit "full" must not be reset
        let legacy_full = r#"{
            "split_tunnel_mode": "full",
            "strategy_id": "flowseal-alt"
        }"#;
        let parsed = serde_json::from_str::<Settings>(legacy_full)
            .unwrap()
            .normalized();
        assert_eq!(parsed.split_tunnel_mode, SplitTunnelMode::Full);
        assert!(parsed.smart_hosts_enabled);

        // Serialization roundtrip with smart_hosts_enabled=false and exclusion_presets
        let mut custom = def.clone();
        custom.smart_hosts_enabled = false;
        custom.exclusion_presets.insert(
            "spotify".into(),
            PresetOverride {
                exclude_winws: true,
                exclude_smart_hosts: true,
            },
        );
        let json = serde_json::to_string(&custom).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert!(!back.smart_hosts_enabled);
        assert_eq!(
            back.exclusion_presets.get("spotify"),
            Some(&PresetOverride {
                exclude_winws: true,
                exclude_smart_hosts: true,
            })
        );

        // Changing only smart_hosts_enabled or exclude_smart_hosts must NOT restart winws
        assert!(!def.engine_affecting_diff(&back));

        // Changing exclude_winws MUST trigger engine restart
        let mut winws_changed = def.clone();
        winws_changed.exclusion_presets.insert(
            "steam".into(),
            PresetOverride {
                exclude_winws: true,
                exclude_smart_hosts: false,
            },
        );
        assert!(def.engine_affecting_diff(&winws_changed));

        // AppSplitMode defaults to All and normalizes app_split_apps
        assert_eq!(def.app_split_mode, AppSplitMode::All);
        assert!(def.app_split_apps.is_empty());

        let mut app_split = def.clone();
        app_split.app_split_mode = AppSplitMode::ExcludeSelected;
        app_split.app_split_apps = vec![
            "  Spotify.exe ".into(),
            "spotify.exe".into(),
            "C:/Games/Steam.exe".into(),
            "   ".into(),
        ];
        let app_split = app_split.normalized();
        assert_eq!(
            app_split.app_split_apps,
            vec!["spotify.exe", r"c:\games\steam.exe"]
        );
        assert!(def.engine_affecting_diff(&app_split));
    }

    #[test]
    fn legacy_settings_preserve_spotify_rpc_fields_regardless_of_feature() {
        let json = r#"{
            "split_tunnel_mode": "domains_only",
            "strategy_id": "flowseal-alt",
            "spotify_rpc_enabled": true,
            "spotify_rpc_client_id": "123456789012345678"
        }"#;
        let parsed = serde_json::from_str::<Settings>(json).unwrap().normalized();
        assert!(parsed.spotify_rpc_enabled);
        assert_eq!(parsed.spotify_rpc_client_id, "123456789012345678");
        let back = serde_json::to_string(&parsed).unwrap();
        assert!(back.contains("\"spotify_rpc_enabled\":true"));
        assert!(back.contains("\"spotify_rpc_client_id\":\"123456789012345678\""));
    }

    #[test]
    fn ui_mode_defaults_simple_for_fresh_and_advanced_for_legacy() {
        assert_eq!(Settings::default().ui_mode, UiMode::Simple);
        let legacy = serde_json::from_str::<Settings>(r#"{"strategy_id":"flowseal-alt"}"#).unwrap();
        assert_eq!(legacy.ui_mode, UiMode::Advanced);
        let mut switched = legacy.clone();
        switched.ui_mode = UiMode::Simple;
        assert!(!legacy.engine_affecting_diff(&switched));
        let back = serde_json::from_str::<Settings>(&serde_json::to_string(&switched).unwrap()).unwrap();
        assert_eq!(back.ui_mode, UiMode::Simple);
    }

    #[test]
    fn auto_check_updates_defaults_true_and_does_not_restart_engine() {
        assert!(Settings::default().auto_check_updates);
        let legacy = serde_json::from_str::<Settings>(r#"{"strategy_id":"flowseal-alt"}"#).unwrap();
        assert!(legacy.auto_check_updates);
        let mut disabled = legacy.clone();
        disabled.auto_check_updates = false;
        assert!(!legacy.engine_affecting_diff(&disabled));
        let back = serde_json::from_str::<Settings>(&serde_json::to_string(&disabled).unwrap()).unwrap();
        assert!(!back.auto_check_updates);
    }
}
