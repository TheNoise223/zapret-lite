use crate::config::{AppSplitMode, PresetOverride, Settings};
use crate::lists;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const PRESETS_EXCLUDE_FILE: &str = "presets-exclude-generated.txt";
pub const PRESETS_IPSET_EXCLUDE_FILE: &str = "presets-ipset-exclude-generated.txt";

#[derive(Debug, Clone, Copy)]
pub struct ExclusionPresetDef {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub domains: &'static [&'static str],
    pub ip_cidrs: &'static [&'static str],
    pub exe_names: &'static [&'static str],
    pub default_exclude_winws: bool,
    pub default_exclude_smart_hosts: bool,
}

const PRESETS: &[ExclusionPresetDef] = &[
    ExclusionPresetDef {
        id: "spotify",
        name: "Spotify",
        description: "Музыкальный клиент и CDN Spotify (защита от обрывов и ошибок входа)",
        domains: &[
            "spotify.com",
            "scdn.co",
            "spotifycdn.com",
            "pscdn.co",
            "spotify.link",
            "spoti.fi",
        ],
        ip_cidrs: &[],
        exe_names: &["Spotify.exe"],
        default_exclude_winws: true,
        default_exclude_smart_hosts: false,
    },
    ExclusionPresetDef {
        id: "steam",
        name: "Steam",
        description: "Магазин, CDN загрузок и веб-компоненты Steam",
        domains: &[
            "steampowered.com",
            "steamcommunity.com",
            "steamstatic.com",
            "steamcontent.com",
            "steamserver.net",
            "steamgames.com",
            "steamusercontent.com",
        ],
        ip_cidrs: &[],
        exe_names: &["steam.exe", "steamwebhelper.exe"],
        default_exclude_winws: false,
        default_exclude_smart_hosts: false,
    },
    ExclusionPresetDef {
        id: "game_launchers",
        name: "Игровые лаунчеры",
        description: "Epic Games, Battle.net, Riot Games, EA App, Ubisoft Connect, GOG",
        domains: &[
            "epicgames.com",
            "epicgames.dev",
            "unrealengine.com",
            "battle.net",
            "blizzard.com",
            "riotgames.com",
            "riotcdn.net",
            "leagueoflegends.com",
            "playvalorant.com",
            "ea.com",
            "origin.com",
            "ubisoft.com",
            "ubi.com",
            "uplay.com",
            "gog.com",
        ],
        ip_cidrs: &[],
        exe_names: &[
            "EpicGamesLauncher.exe",
            "Battle.net.exe",
            "RiotClientServices.exe",
            "EADesktop.exe",
            "upc.exe",
        ],
        default_exclude_winws: false,
        default_exclude_smart_hosts: false,
    },
    ExclusionPresetDef {
        id: "ru_services",
        name: "RU-сервисы и банки",
        description: "Дополнительные российские банки, платежи, кинотеатры и сервисы сверх list-exclude.txt",
        domains: &[
            "kinopoisk.ru",
            "avito.ru",
            "2gis.ru",
            "2gis.com",
            "pochta.ru",
            "cdek.ru",
            "rzd.ru",
            "nspk.ru",
            "miraccept.ru",
            "raiffeisen.ru",
            "open.ru",
            "sovcombank.ru",
            "pochtabank.ru",
            "mtsbank.ru",
            "ozonbank.ru",
            "yandex.bank",
            "domclick.ru",
            "hh.ru",
            "drom.ru",
            "auto.ru",
            "cian.ru",
            "rutube.ru",
            "ivi.ru",
            "okko.tv",
            "kion.ru",
            "premier.one",
            "wink.ru",
        ],
        ip_cidrs: &[],
        exe_names: &[],
        default_exclude_winws: false,
        default_exclude_smart_hosts: false,
    },
    ExclusionPresetDef {
        id: "office_calls",
        name: "Работа и звонки",
        description: "Zoom, Microsoft Teams, Webex, Контур и Яндекс Телемост",
        domains: &[
            "zoom.us",
            "zoom.com",
            "zoomgov.com",
            "teams.microsoft.com",
            "teams.live.com",
            "skype.com",
            "office.com",
            "office365.com",
            "webex.com",
            "telemost.yandex.ru",
            "kontur.ru",
        ],
        ip_cidrs: &[],
        exe_names: &["Zoom.exe", "ms-teams.exe", "Teams.exe"],
        default_exclude_winws: false,
        default_exclude_smart_hosts: false,
    },
];

impl ExclusionPresetDef {
    pub fn display_name(&self) -> &'static str {
        match self.id {
            "game_launchers" => crate::i18n::tr("Игровые лаунчеры", "Game launchers"),
            "ru_services" => crate::i18n::tr("RU-сервисы и банки", "RU services & banks"),
            "office_calls" => crate::i18n::tr("Работа и звонки", "Work & calls"),
            _ => self.name,
        }
    }

    pub fn display_description(&self) -> &'static str {
        match self.id {
            "spotify" => crate::i18n::tr(
                "Музыкальный клиент и CDN Spotify (защита от обрывов и ошибок входа)",
                "Spotify desktop client and CDN (prevents disconnects and login errors)",
            ),
            "steam" => crate::i18n::tr(
                "Магазин, CDN загрузок и веб-компоненты Steam",
                "Steam store, download CDN, and web components",
            ),
            "game_launchers" => crate::i18n::tr(
                "Epic Games, Battle.net, Riot Games, EA App, Ubisoft Connect, GOG",
                "Epic Games, Battle.net, Riot Games, EA App, Ubisoft Connect, GOG",
            ),
            "ru_services" => crate::i18n::tr(
                "Дополнительные российские банки, платежи, кинотеатры и сервисы сверх list-exclude.txt",
                "Additional Russian banks, payments, streaming, and local services beyond list-exclude.txt",
            ),
            "office_calls" => crate::i18n::tr(
                "Zoom, Microsoft Teams, Webex, Контур и Яндекс Телемост",
                "Zoom, Microsoft Teams, Webex, Kontur, and Yandex Telemost",
            ),
            _ => self.description,
        }
    }
}

pub fn all_presets() -> &'static [ExclusionPresetDef] {
    PRESETS
}

pub fn effective_override(settings: &Settings, preset: &ExclusionPresetDef) -> PresetOverride {
    settings
        .exclusion_presets
        .get(preset.id)
        .copied()
        .unwrap_or(PresetOverride {
            exclude_winws: preset.default_exclude_winws,
            exclude_smart_hosts: preset.default_exclude_smart_hosts,
        })
}

/// Returns true if two settings differ in `exclude_winws` for any known preset.
pub fn winws_presets_differ(a: &Settings, b: &Settings) -> bool {
    PRESETS.iter().any(|p| {
        effective_override(a, p).exclude_winws != effective_override(b, p).exclude_winws
    })
}

/// Returns true if two settings differ in `exclude_smart_hosts` for any known preset.
pub fn smart_hosts_presets_differ(a: &Settings, b: &Settings) -> bool {
    PRESETS.iter().any(|p| {
        effective_override(a, p).exclude_smart_hosts != effective_override(b, p).exclude_smart_hosts
    })
}

/// Domains excluded from `winws` by active presets (sorted, deduplicated).
pub fn winws_preset_domains(settings: &Settings) -> Vec<String> {
    let mut set = BTreeSet::new();
    for preset in PRESETS {
        if effective_override(settings, preset).exclude_winws {
            for &d in preset.domains {
                if let Some(norm) = lists::normalize_domain(d) {
                    set.insert(norm);
                }
            }
        }
    }
    set.into_iter().collect()
}

/// IP CIDRs excluded from `winws` by active presets (sorted, deduplicated).
pub fn winws_preset_ip_cidrs(settings: &Settings) -> Vec<String> {
    let mut set = BTreeSet::new();
    for preset in PRESETS {
        if effective_override(settings, preset).exclude_winws {
            for &cidr in preset.ip_cidrs {
                let clean = cidr.trim();
                if !clean.is_empty() {
                    set.insert(clean.to_string());
                }
            }
        }
    }
    set.into_iter().collect()
}

/// Union of domains excluded from `winws` (active presets + `list-exclude-user.txt`),
/// used for pruning `bin/lists/list-auto.txt`.
pub fn all_winws_excluded_domains(root: &Path, settings: &Settings) -> Vec<String> {
    let mut set: BTreeSet<String> = winws_preset_domains(settings).into_iter().collect();
    for d in lists::read_domain_entries(root, "list-exclude-user.txt") {
        set.insert(d);
    }
    set.into_iter().collect()
}

/// Union of domains excluded from `SmartHosts` (active presets with `exclude_smart_hosts`
/// + `bin/lists/smarthosts-exclude-user.txt`).
pub fn smart_hosts_excluded_domains(root: &Path, settings: &Settings) -> Vec<String> {
    let mut set = BTreeSet::new();
    for preset in PRESETS {
        if effective_override(settings, preset).exclude_smart_hosts {
            for &d in preset.domains {
                if let Some(norm) = lists::normalize_domain(d) {
                    set.insert(norm);
                }
            }
        }
    }
    for d in lists::read_domain_entries(root, "smarthosts-exclude-user.txt") {
        set.insert(d);
    }
    set.into_iter().collect()
}

/// Executable names excluded from `winws` by active presets (lowercase, sorted, deduplicated).
pub fn winws_preset_exe_names(settings: &Settings) -> Vec<String> {
    let mut set = BTreeSet::new();
    for preset in PRESETS {
        if effective_override(settings, preset).exclude_winws {
            for &exe in preset.exe_names {
                let clean = exe.trim().to_ascii_lowercase();
                if !clean.is_empty() {
                    set.insert(clean);
                }
            }
        }
    }
    set.into_iter().collect()
}

/// Effective list of executables for `AppSplitController`:
/// in `ExcludeSelected` mode, merges user-selected `app_split_apps` with `exe_names`
/// from all presets where `exclude_winws == true`.
pub fn effective_app_split_apps(settings: &Settings) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for app in &settings.app_split_apps {
        let clean = app.trim().replace('/', "\\").to_ascii_lowercase();
        if !clean.is_empty() && !out.iter().any(|x| x == &clean) {
            out.push(clean);
        }
    }
    if settings.app_split_mode == AppSplitMode::ExcludeSelected {
        for exe in winws_preset_exe_names(settings) {
            if !out.iter().any(|x| x == &exe) {
                out.push(exe);
            }
        }
    }
    out
}

/// Domains of presets with either `exclude_winws` or `exclude_smart_hosts` enabled,
/// watched by the external Windows `hosts` conflict detector.
pub fn watched_hosts_conflict_domains(settings: &Settings) -> Vec<String> {
    let mut set = BTreeSet::new();
    for preset in PRESETS {
        let ov = effective_override(settings, preset);
        if ov.exclude_winws || ov.exclude_smart_hosts {
            for &d in preset.domains {
                if let Some(norm) = lists::normalize_domain(d) {
                    set.insert(norm);
                }
            }
        }
    }
    set.into_iter().collect()
}

fn preset_list_path(root: &Path, filename: &str) -> PathBuf {
    root.join("bin").join("lists").join(filename)
}

fn write_atomic_list(path: &Path, header: &str, entries: &[String]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create lists dir: {e}"))?;
    }
    let mut text = String::from(header);
    for entry in entries {
        text.push_str(entry);
        text.push('\n');
    }
    let tmp = path.with_extension("txt.tmp");
    fs::write(&tmp, text.as_bytes()).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("replace {}: {e}", path.display()))
}

/// Generates `bin/lists/presets-exclude-generated.txt` and
/// `bin/lists/presets-ipset-exclude-generated.txt` atomically from active presets.
pub fn sync_preset_files(root: &Path, settings: &Settings) -> Result<(usize, usize), String> {
    let domains = winws_preset_domains(settings);
    let ip_cidrs = winws_preset_ip_cidrs(settings);

    write_atomic_list(
        &preset_list_path(root, PRESETS_EXCLUDE_FILE),
        "# Auto-generated by zapret-lite exclusion presets. Do not edit manually.\n",
        &domains,
    )?;
    write_atomic_list(
        &preset_list_path(root, PRESETS_IPSET_EXCLUDE_FILE),
        "# Auto-generated by zapret-lite exclusion presets. Do not edit manually.\n",
        &ip_cidrs,
    )?;

    Ok((domains.len(), ip_cidrs.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_enable_spotify_winws_only_and_sync_files() {
        let root = std::env::temp_dir().join(format!(
            "zapret_lite_presets_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);

        let settings = Settings::default();
        let (dom_n, ip_n) = sync_preset_files(&root, &settings).unwrap();
        assert!(dom_n >= 6, "Spotify domains should be enabled by default");
        assert_eq!(ip_n, 0);

        let content = fs::read_to_string(preset_list_path(&root, PRESETS_EXCLUDE_FILE)).unwrap();
        assert!(content.contains("spotify.com"));
        assert!(content.contains("scdn.co"));
        assert!(!content.contains("steampowered.com"));

        // SmartHosts exclusion for Spotify defaults to false
        let sh_excl = smart_hosts_excluded_domains(&root, &settings);
        assert!(!sh_excl.iter().any(|d| d == "spotify.com"));

        let _ = fs::remove_dir_all(&root);
    }
}
