use crate::config::{sanitize_port_spec, Settings, SplitTunnelMode};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

pub const DISCORD_MEDIA_DOMAINS: &str = "discord.media,gateway.discord.gg,discord.com,discordapp.com,discordapp.net,discordcdn.com,discord.gg,dis.gd,discord.co,discord.app,tenor.com,tenor.co,giphy.com";
const DEFAULT_WF_TCP: &str = "80,443,2053,2083,2087,2096,8443";
const DEFAULT_WF_UDP: &str = "443,19294-19344,50000-65535";

pub const TOKEN_GAME_TCP: &str = "{{GAME_TCP}}";
pub const TOKEN_GAME_UDP: &str = "{{GAME_UDP}}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Winws,
    Winws2,
}

impl EngineKind {
    pub fn exe_name(self) -> &'static str {
        match self {
            Self::Winws => "winws.exe",
            Self::Winws2 => "winws2.exe",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Winws => "winws",
            Self::Winws2 => "winws2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StrategySource {
    #[default]
    Builtin,
    FlowsealV1,
    FlowsealV2,
    Kinlay0,
    Zapret2Lua,
}

impl StrategySource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "Встроенные",
            Self::FlowsealV1 => "Flowseal v1",
            Self::FlowsealV2 => "Flowseal v2",
            Self::Kinlay0 => "kinlay0",
            Self::Zapret2Lua => "zapret2 Lua",
        }
    }

    pub const ALL: [StrategySource; 5] = [
        Self::Builtin,
        Self::FlowsealV1,
        Self::FlowsealV2,
        Self::Kinlay0,
        Self::Zapret2Lua,
    ];
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    pub engine: EngineKind,
    #[serde(default)]
    pub source: StrategySource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub engine: EngineKind,
    pub source: StrategySource,
    /// Raw argument tokens with `{{GAME_TCP}}` / `{{GAME_UDP}}` placeholders.
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StrategyRegistry {
    pub updated_at_epoch: u64,
    pub entries: Vec<RegistryEntry>,
}

static REGISTRY_CACHE: RwLock<Option<(PathBuf, StrategyRegistry)>> = RwLock::new(None);

pub fn registry_path(root: &Path) -> PathBuf {
    root.join("strategies").join("registry.json")
}

pub fn builtin_strategies() -> Vec<StrategyMeta> {
    vec![
        StrategyMeta {
            id: "flowseal-alt".into(),
            name: "Flowseal ALT (fakedsplit)".into(),
            description: "Основной рабочий пресет (активен в текущем конфиге zapret2).".into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-alt11".into(),
            name: "Flowseal ALT11 (seqovl=681)".into(),
            description: "Усиленный вариант для YouTube 4K и Discord (repeats=11).".into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-general".into(),
            name: "Flowseal General (multisplit)".into(),
            description: "Мягкий режим без фейковых пакетов.".into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-fake-tls-auto".into(),
            name: "Flowseal Fake TLS Auto".into(),
            description: "badseq + fake ClientHello (часто хорошо подходит для игр).".into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-simple-fake".into(),
            name: "Flowseal Simple Fake".into(),
            description: "Упрощённый пресет с hostfakesplit для Google.".into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "zapret2-ru-ultimate".into(),
            name: "zapret2 RU Ultimate (Lua)".into(),
            description: "Флагманский профиль на ядре winws2 с Lua-десинхронизацией.".into(),
            engine: EngineKind::Winws2,
            source: StrategySource::Builtin,
        },
    ]
}

fn load_registry_from_disk(root: &Path) -> StrategyRegistry {
    let path = registry_path(root);
    let Ok(raw) = fs::read_to_string(path) else {
        return StrategyRegistry::default();
    };
    serde_json::from_str::<StrategyRegistry>(raw.trim_start_matches('\u{FEFF}')).unwrap_or_default()
}

pub fn reload_registry(root: &Path) -> StrategyRegistry {
    let reg = load_registry_from_disk(root);
    if let Ok(mut g) = REGISTRY_CACHE.write() {
        *g = Some((root.to_path_buf(), reg.clone()));
    }
    reg
}

fn with_registry<R>(root: &Path, f: impl FnOnce(&StrategyRegistry) -> R) -> R {
    if let Ok(g) = REGISTRY_CACHE.read() {
        if let Some((cached_root, reg)) = g.as_ref() {
            if cached_root == root {
                return f(reg);
            }
        }
    }
    let reg = load_registry_from_disk(root);
    let res = f(&reg);
    if let Ok(mut g) = REGISTRY_CACHE.write() {
        *g = Some((root.to_path_buf(), reg));
    }
    res
}

pub fn all_strategies(root: &Path) -> Vec<StrategyMeta> {
    let mut out = builtin_strategies();
    with_registry(root, |reg| {
        for e in &reg.entries {
            if !out.iter().any(|m| m.id == e.id) {
                out.push(StrategyMeta {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    description: e.description.clone(),
                    engine: e.engine,
                    source: e.source,
                });
            }
        }
    });
    out
}

pub fn find_in(root: &Path, id: &str) -> Option<StrategyMeta> {
    all_strategies(root).into_iter().find(|s| s.id == id)
}

/// Curated fast subset for watchdog auto-healing and quick auto-tune (~8 candidates).
pub fn fast_auto_tune_ids(root: &Path) -> Vec<String> {
    let preferred = [
        "flowseal-alt",
        "flowseal-alt11",
        "flowseal-general",
        "flowseal-fake-tls-auto",
        "flowseal-simple-fake",
        "zapret2-ru-ultimate",
        "flowseal-v2:alt",
        "flowseal-v2:alt11",
        "kinlay0:double-fake",
        "kinlay0:circular",
    ];
    let all = all_strategies(root);
    preferred
        .into_iter()
        .filter(|id| all.iter().any(|m| m.id == *id))
        .map(str::to_string)
        .collect()
}

pub fn auto_hostlist_path(bin_dir: &Path) -> String {
    bin_dir
        .join("lists")
        .join("list-auto.txt")
        .to_string_lossy()
        .replace('\\', "/")
}

#[derive(Debug, Clone)]
pub struct BuiltCommand {
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub engine: EngineKind,
    pub args: Vec<String>,
}

pub fn build_command(root: &Path, settings: &Settings) -> Result<BuiltCommand, String> {
    let bin_dir = root.join("bin");
    let auto_path = settings
        .auto_hostlist_enabled
        .then(|| auto_hostlist_path(&bin_dir));

    let (engine, args) = if is_builtin(&settings.strategy_id) {
        let eng = if settings.strategy_id == "zapret2-ru-ultimate" {
            EngineKind::Winws2
        } else {
            EngineKind::Winws
        };
        let built = if eng == EngineKind::Winws2 {
            build_ru_ultimate_args(auto_path.as_deref())
        } else {
            build_flowseal_args(
                &settings.strategy_id,
                settings.split_tunnel_mode,
                &settings.game_filter_tcp,
                &settings.game_filter_udp,
                auto_path.as_deref(),
            )
        };
        (eng, built)
    } else {
        let entry = with_registry(root, |reg| {
            reg.entries.iter().find(|e| e.id == settings.strategy_id).cloned()
        })
        .ok_or_else(|| format!("Неизвестная стратегия: {}", settings.strategy_id))?;

        let built = resolve_template_args(
            &entry.args,
            settings.split_tunnel_mode,
            &settings.game_filter_tcp,
            &settings.game_filter_udp,
            auto_path.as_deref(),
        );
        (entry.engine, built)
    };

    let exe = bin_dir.join(engine.exe_name());
    if !exe.is_file() {
        return Err(format!("Не найден бинарник движка: {}", exe.display()));
    }

    Ok(BuiltCommand {
        exe,
        cwd: bin_dir,
        engine,
        args,
    })
}

fn is_builtin(id: &str) -> bool {
    matches!(
        id,
        "flowseal-alt"
            | "flowseal-alt11"
            | "flowseal-general"
            | "flowseal-fake-tls-auto"
            | "flowseal-simple-fake"
            | "zapret2-ru-ultimate"
    )
}

/// Resolves synced `.bat`/Lua template args according to mode, game port filters, and auto-hostlist.
pub fn resolve_template_args(
    template: &[String],
    mode: SplitTunnelMode,
    game_filter_tcp: &str,
    game_filter_udp: &str,
    auto_path: Option<&str>,
) -> Vec<String> {
    let is_game = mode == SplitTunnelMode::GameMode;
    let is_strict = mode == SplitTunnelMode::Strict;
    let game_tcp = sanitize_port_spec(game_filter_tcp);
    let game_udp = sanitize_port_spec(game_filter_udp);

    // Split into global prefix (before first --new / --new=...) and individual profile blocks.
    let mut prefix = Vec::new();
    let mut blocks: Vec<(String, Vec<String>)> = Vec::new();
    let mut cur_sep: Option<String> = None;
    let mut cur_block: Vec<String> = Vec::new();

    for raw in template {
        if raw == "--new" || raw.starts_with("--new=") {
            if let Some(sep) = cur_sep.replace(raw.clone()) {
                blocks.push((sep, std::mem::take(&mut cur_block)));
            }
        } else if cur_sep.is_none() {
            // Also detect Flowseal v2 `--template=...` placed before the first `--new`.
            if raw.starts_with("--template=") {
                cur_sep = Some(String::new());
                cur_block.push(raw.clone());
            } else {
                prefix.push(raw.clone());
            }
        } else {
            cur_block.push(raw.clone());
        }
    }
    if let Some(sep) = cur_sep {
        blocks.push((sep, cur_block));
    }

    // Substitute or strip {{GAME_TCP}} / {{GAME_UDP}} in global prefix.
    let mut out = Vec::with_capacity(template.len() + 4);
    for arg in prefix {
        if let Some(sub) = substitute_game_tokens(&arg, is_game, &game_tcp, &game_udp) {
            out.push(sub);
        }
    }

    // Keep track of whether global prefix itself contains a plain winws section.
    let mut emitted_any_block = false;
    for (sep, mut block) in blocks {
        let is_template_def = block.iter().any(|a| a.starts_with("--template="));
        let is_game_block = block
            .iter()
            .any(|a| a.contains(TOKEN_GAME_TCP) || a.contains(TOKEN_GAME_UDP));

        if is_game_block && !is_game {
            continue;
        }
        if is_strict && !is_template_def {
            let has_general = block
                .iter()
                .any(|a| a.contains("list-general.txt") || a.contains("ipset-all.txt"));
            if has_general {
                continue;
            }
        }

        // Substitute game tokens inside block (when GameMode is active).
        block = block
            .into_iter()
            .filter_map(|a| substitute_game_tokens(&a, is_game, &game_tcp, &game_udp))
            .collect();

        if block.is_empty() {
            continue;
        }

        if let Some(auto) = auto_path {
            if !is_template_def && !is_strict {
                inject_auto_into_block(&mut block, &format!("--hostlist-auto={auto}"));
            }
        }

        if !sep.is_empty() && (emitted_any_block || !out.is_empty()) {
            out.push(sep);
        }
        emitted_any_block = true;
        out.extend(block);
    }

    // Also allow auto_hostlist on single-block strategies (e.g. standalone Lua presets).
    if !emitted_any_block && !is_strict {
        if let Some(auto) = auto_path {
            inject_auto_into_block(&mut out, &format!("--hostlist-auto={auto}"));
        }
    }

    out
}

fn substitute_game_tokens(arg: &str, is_game: bool, tcp: &str, udp: &str) -> Option<String> {
    if !arg.contains(TOKEN_GAME_TCP) && !arg.contains(TOKEN_GAME_UDP) {
        return Some(arg.to_string());
    }
    if is_game {
        Some(
            arg.replace(TOKEN_GAME_TCP, tcp)
                .replace(TOKEN_GAME_UDP, udp),
        )
    } else {
        // Strip ",{{GAME_TCP}}" / "{{GAME_TCP}}," etc. cleanly inside --wf-* flags.
        let cleaned = arg
            .replace(&format!(",{TOKEN_GAME_TCP}"), "")
            .replace(&format!("{TOKEN_GAME_TCP},"), "")
            .replace(TOKEN_GAME_TCP, "")
            .replace(&format!(",{TOKEN_GAME_UDP}"), "")
            .replace(&format!("{TOKEN_GAME_UDP},"), "")
            .replace(TOKEN_GAME_UDP, "");
        if cleaned.ends_with('=') {
            None
        } else {
            Some(cleaned)
        }
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

fn common_list_filters() -> [String; 6] {
    [
        s("--hostlist=lists/list-general.txt"),
        s("--hostlist=lists/list-general-user.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--hostlist-exclude=lists/list-exclude-user.txt"),
        s("--ipset-exclude=lists/ipset-exclude.txt"),
        s("--ipset-exclude=lists/ipset-exclude-user.txt"),
    ]
}

fn common_ipset_filters() -> [String; 5] {
    [
        s("--ipset=lists/ipset-all.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--hostlist-exclude=lists/list-exclude-user.txt"),
        s("--ipset-exclude=lists/ipset-exclude.txt"),
        s("--ipset-exclude=lists/ipset-exclude-user.txt"),
    ]
}

fn discord_udp_block() -> Vec<String> {
    vec![
        s("--filter-udp=19294-19344,50000-65535"),
        s("--dpi-desync=fake"),
        s("--dpi-desync-any-protocol=1"),
        s("--dpi-desync-cutoff=n4"),
        s("--dpi-desync-fake-discord=ACTIVE_DISCORD_UDP.bin"),
        s("--dpi-desync-fake-stun=ACTIVE_DISCORD_UDP.bin"),
        s("--dpi-desync-fake-unknown-udp=ACTIVE_DISCORD_UDP.bin"),
        s("--dpi-desync-repeats=6"),
    ]
}

fn quic_section(filters: [String; 6], repeats: &str) -> Vec<String> {
    let mut v = vec![s("--filter-udp=443")];
    v.extend(filters);
    v.push(s("--dpi-desync=fake"));
    v.push(format!("--dpi-desync-repeats={repeats}"));
    v.push(s("--dpi-desync-fake-quic=quic_initial_www_google_com.bin"));
    v
}

fn ipset_quic_section(repeats: &str) -> Vec<String> {
    let mut v = vec![s("--filter-udp=443")];
    v.extend(common_ipset_filters());
    v.push(s("--dpi-desync=fake"));
    v.push(format!("--dpi-desync-repeats={repeats}"));
    v.push(s("--dpi-desync-fake-quic=quic_initial_www_google_com.bin"));
    v
}

fn push_section(args: &mut Vec<String>, section: Vec<String>) {
    args.push(s("--new"));
    args.extend(section);
}

fn build_flowseal_args(
    preset_id: &str,
    mode: SplitTunnelMode,
    game_filter_tcp: &str,
    game_filter_udp: &str,
    auto_path: Option<&str>,
) -> Vec<String> {
    let is_game = mode == SplitTunnelMode::GameMode;
    let is_strict = mode == SplitTunnelMode::Strict;
    let game_tcp = sanitize_port_spec(game_filter_tcp);
    let game_udp = sanitize_port_spec(game_filter_udp);

    let wf_tcp = if is_game {
        format!("--wf-tcp={DEFAULT_WF_TCP},{game_tcp}")
    } else {
        format!("--wf-tcp={DEFAULT_WF_TCP}")
    };
    let wf_udp = if is_game {
        format!("--wf-udp={DEFAULT_WF_UDP},{game_udp}")
    } else {
        format!("--wf-udp={DEFAULT_WF_UDP}")
    };

    let mut args = vec![wf_tcp.clone(), wf_udp.clone()];

    match preset_id {
        "flowseal-alt11" => {
            args.extend(quic_section(common_list_filters(), "11"));
            push_section(&mut args, discord_udp_block());
            push_section(
                &mut args,
                vec![
                    format!("--filter-tcp={DEFAULT_WF_TCP}"),
                    format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"),
                    s("--dpi-desync=fake,multisplit"),
                    s("--dpi-desync-split-seqovl=681"),
                    s("--dpi-desync-split-pos=1"),
                    s("--dpi-desync-fooling=ts"),
                    s("--dpi-desync-repeats=8"),
                    s("--dpi-desync-split-seqovl-pattern=tls_clienthello_www_google_com.bin"),
                    s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                ],
            );
            push_section(
                &mut args,
                vec![
                    s("--filter-tcp=443"),
                    s("--hostlist=lists/list-google.txt"),
                    s("--ip-id=zero"),
                    s("--dpi-desync=fake,multisplit"),
                    s("--dpi-desync-split-seqovl=681"),
                    s("--dpi-desync-split-pos=1"),
                    s("--dpi-desync-fooling=ts"),
                    s("--dpi-desync-repeats=8"),
                    s("--dpi-desync-split-seqovl-pattern=tls_clienthello_www_google_com.bin"),
                    s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                ],
            );
            let mut gen = vec![s("--filter-tcp=80,443")];
            gen.extend(common_list_filters());
            gen.extend([
                s("--dpi-desync=fake,multisplit"),
                s("--dpi-desync-split-seqovl=664"),
                s("--dpi-desync-split-pos=1"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-repeats=8"),
                s("--dpi-desync-split-seqovl-pattern=tls_clienthello_max_ru.bin"),
                s("--dpi-desync-fake-tls=stun2.bin"),
                s("--dpi-desync-fake-tls=tls_clienthello_max_ru.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, gen);
            push_section(&mut args, ipset_quic_section("11"));
            let mut fb = vec![s("--filter-tcp=80,443,8443")];
            fb.extend(common_ipset_filters());
            fb.extend([
                s("--dpi-desync=fake,multisplit"),
                s("--dpi-desync-split-seqovl=664"),
                s("--dpi-desync-split-pos=1"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-repeats=8"),
                s("--dpi-desync-split-seqovl-pattern=tls_clienthello_max_ru.bin"),
                s("--dpi-desync-fake-tls=stun2.bin"),
                s("--dpi-desync-fake-tls=tls_clienthello_max_ru.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, fb);
        }
        "flowseal-alt" => {
            args.extend(quic_section(common_list_filters(), "6"));
            push_section(&mut args, discord_udp_block());
            push_section(
                &mut args,
                vec![
                    format!("--filter-tcp={DEFAULT_WF_TCP}"),
                    format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"),
                    s("--dpi-desync=fake,multisplit"),
                    s("--dpi-desync-split-pos=1"),
                    s("--dpi-desync-repeats=6"),
                    s("--dpi-desync-fooling=ts"),
                    s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                ],
            );
            push_section(
                &mut args,
                vec![
                    s("--filter-tcp=443"),
                    s("--hostlist=lists/list-google.txt"),
                    s("--ip-id=zero"),
                    s("--dpi-desync=fake,fakedsplit"),
                    s("--dpi-desync-repeats=6"),
                    s("--dpi-desync-fooling=ts"),
                    s("--dpi-desync-fakedsplit-pattern=0x00"),
                    s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                ],
            );
            let mut gen = vec![s("--filter-tcp=80,443")];
            gen.extend(common_list_filters());
            gen.extend([
                s("--dpi-desync=fake,fakedsplit"),
                s("--dpi-desync-repeats=6"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-fakedsplit-pattern=0x00"),
                s("--dpi-desync-fake-tls=stun.bin"),
                s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, gen);
            push_section(&mut args, ipset_quic_section("6"));
            let mut fb = vec![s("--filter-tcp=80,443,8443")];
            fb.extend(common_ipset_filters());
            fb.extend([
                s("--dpi-desync=fake,fakedsplit"),
                s("--dpi-desync-repeats=6"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-fakedsplit-pattern=0x00"),
                s("--dpi-desync-fake-tls=stun.bin"),
                s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, fb);
        }
        "flowseal-fake-tls-auto" => {
            args.extend(quic_section(common_list_filters(), "11"));
            push_section(&mut args, discord_udp_block());
            push_section(
                &mut args,
                vec![
                    format!("--filter-tcp={DEFAULT_WF_TCP}"),
                    format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"),
                    s("--dpi-desync=fake,multidisorder"),
                    s("--dpi-desync-split-pos=1,midsld"),
                    s("--dpi-desync-repeats=11"),
                    s("--dpi-desync-fooling=badseq"),
                    s("--dpi-desync-fake-tls=0x00000000"),
                    s("--dpi-desync-fake-tls=!"),
                    s("--dpi-desync-fake-tls-mod=rnd,dupsid,sni=www.google.com"),
                ],
            );
            push_section(
                &mut args,
                vec![
                    s("--filter-tcp=443"),
                    s("--hostlist=lists/list-google.txt"),
                    s("--ip-id=zero"),
                    s("--dpi-desync=fake,multidisorder"),
                    s("--dpi-desync-split-pos=1,midsld"),
                    s("--dpi-desync-repeats=11"),
                    s("--dpi-desync-fooling=badseq"),
                    s("--dpi-desync-fake-tls=0x00000000"),
                    s("--dpi-desync-fake-tls=!"),
                    s("--dpi-desync-fake-tls-mod=rnd,dupsid,sni=www.google.com"),
                ],
            );
            let mut gen = vec![s("--filter-tcp=80,443")];
            gen.extend(common_list_filters());
            gen.extend([
                s("--dpi-desync=fake,multidisorder"),
                s("--dpi-desync-split-pos=1,midsld"),
                s("--dpi-desync-repeats=11"),
                s("--dpi-desync-fooling=badseq"),
                s("--dpi-desync-fake-tls=0x00000000"),
                s("--dpi-desync-fake-tls=!"),
                s("--dpi-desync-fake-tls-mod=rnd,dupsid,sni=www.google.com"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, gen);
            push_section(&mut args, ipset_quic_section("11"));
            let mut fb = vec![s("--filter-tcp=80,443,8443")];
            fb.extend(common_ipset_filters());
            fb.extend([
                s("--dpi-desync=fake,multidisorder"),
                s("--dpi-desync-split-pos=1,midsld"),
                s("--dpi-desync-repeats=11"),
                s("--dpi-desync-fooling=badseq"),
                s("--dpi-desync-fake-tls=0x00000000"),
                s("--dpi-desync-fake-tls=!"),
                s("--dpi-desync-fake-tls-mod=rnd,dupsid,sni=www.google.com"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, fb);
        }
        "flowseal-simple-fake" => {
            args.extend(quic_section(common_list_filters(), "6"));
            push_section(&mut args, discord_udp_block());
            push_section(
                &mut args,
                vec![
                    format!("--filter-tcp={DEFAULT_WF_TCP}"),
                    format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"),
                    s("--dpi-desync=fake"),
                    s("--dpi-desync-repeats=6"),
                    s("--dpi-desync-fooling=ts"),
                    s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                ],
            );
            push_section(
                &mut args,
                vec![
                    s("--filter-tcp=443"),
                    s("--hostlist=lists/list-google.txt"),
                    s("--ip-id=zero"),
                    s("--dpi-desync=hostfakesplit"),
                    s("--dpi-desync-fooling=ts"),
                    s("--dpi-desync-hostfakesplit-mod=host=www.google.com"),
                ],
            );
            let mut gen = vec![s("--filter-tcp=80,443")];
            gen.extend(common_list_filters());
            gen.extend([
                s("--dpi-desync=fake"),
                s("--dpi-desync-repeats=6"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, gen);
            push_section(&mut args, ipset_quic_section("6"));
            let mut fb = vec![s("--filter-tcp=80,443,8443")];
            fb.extend(common_ipset_filters());
            fb.extend([
                s("--dpi-desync=fake"),
                s("--dpi-desync-repeats=6"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
            ]);
            push_section(&mut args, fb);
        }
        _ => {
            args.extend(quic_section(common_list_filters(), "6"));
            push_section(&mut args, discord_udp_block());
            push_section(
                &mut args,
                vec![
                    format!("--filter-tcp={DEFAULT_WF_TCP}"),
                    format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"),
                    s("--dpi-desync=multisplit"),
                    s("--dpi-desync-split-seqovl=681"),
                    s("--dpi-desync-split-pos=1"),
                    s("--dpi-desync-split-seqovl-pattern=tls_clienthello_www_google_com.bin"),
                ],
            );
            push_section(
                &mut args,
                vec![
                    s("--filter-tcp=443"),
                    s("--hostlist=lists/list-google.txt"),
                    s("--ip-id=zero"),
                    s("--dpi-desync=multisplit"),
                    s("--dpi-desync-split-seqovl=681"),
                    s("--dpi-desync-split-pos=1"),
                    s("--dpi-desync-split-seqovl-pattern=tls_clienthello_www_google_com.bin"),
                ],
            );
            let mut gen = vec![s("--filter-tcp=80,443")];
            gen.extend(common_list_filters());
            gen.extend([
                s("--dpi-desync=multisplit"),
                s("--dpi-desync-split-seqovl=568"),
                s("--dpi-desync-split-pos=1"),
                s("--dpi-desync-split-seqovl-pattern=tls_clienthello_4pda_to.bin"),
            ]);
            push_section(&mut args, gen);
            push_section(&mut args, ipset_quic_section("6"));
            let mut fb = vec![s("--filter-tcp=80,443,8443")];
            fb.extend(common_ipset_filters());
            fb.extend([
                s("--dpi-desync=multisplit"),
                s("--dpi-desync-split-seqovl=568"),
                s("--dpi-desync-split-pos=1"),
            ]);
            push_section(&mut args, fb);
        }
    }

    if let Some(auto) = auto_path {
        args = inject_auto_hostlist(args, auto);
    }

    if is_game {
        push_section(
            &mut args,
            vec![
                format!("--filter-tcp={game_tcp}"),
                s("--ipset=lists/ipset-all.txt"),
                s("--ipset-exclude=lists/ipset-exclude.txt"),
                s("--ipset-exclude=lists/ipset-exclude-user.txt"),
                s("--dpi-desync=fake,fakedsplit"),
                s("--dpi-desync-repeats=6"),
                s("--dpi-desync-any-protocol=1"),
                s("--dpi-desync-cutoff=n4"),
                s("--dpi-desync-fooling=ts"),
                s("--dpi-desync-fakedsplit-pattern=0x00"),
                s("--dpi-desync-fake-tls=stun.bin"),
                s("--dpi-desync-fake-tls=tls_clienthello_www_google_com.bin"),
                s("--dpi-desync-fake-http=tls_clienthello_max_ru.bin"),
                s("--dpi-desync-fake-unknown=stun.bin"),
                s("--dpi-desync-fake-unknown=tls_clienthello_www_google_com.bin"),
            ],
        );
        push_section(
            &mut args,
            vec![
                format!("--filter-udp={game_udp}"),
                s("--ipset=lists/ipset-all.txt"),
                s("--ipset-exclude=lists/ipset-exclude.txt"),
                s("--ipset-exclude=lists/ipset-exclude-user.txt"),
                s("--dpi-desync=fake"),
                s("--dpi-desync-repeats=12"),
                s("--dpi-desync-any-protocol=1"),
                s("--dpi-desync-fake-unknown-udp=ACTIVE_GAME_UDP.bin"),
                s("--dpi-desync-cutoff=n3"),
            ],
        );
    }

    if is_strict {
        let mut kept: Vec<String> = vec![wf_tcp, wf_udp];
        let mut first_block = true;
        for block in split_new_blocks(&args) {
            let has_general = block
                .iter()
                .any(|a| a.contains("list-general.txt") || a.contains("ipset-all.txt"));
            if !has_general && !block.is_empty() {
                if !first_block {
                    kept.push(s("--new"));
                }
                first_block = false;
                kept.extend(block);
            }
        }
        args = kept;
    }

    args
}

fn split_new_blocks(args: &[String]) -> Vec<Vec<String>> {
    let mut blocks = Vec::new();
    let mut current = Vec::new();
    for arg in args {
        if arg == "--new" {
            blocks.push(std::mem::take(&mut current));
        } else if !arg.starts_with("--wf-tcp=") && !arg.starts_with("--wf-udp=") {
            current.push(arg.clone());
        }
    }
    if !current.is_empty() {
        blocks.push(current);
    }
    blocks
}

fn inject_auto_hostlist(args: Vec<String>, auto_path: &str) -> Vec<String> {
    let auto_arg = format!("--hostlist-auto={auto_path}");
    let mut out = Vec::with_capacity(args.len() + 4);
    let mut block = Vec::new();
    for arg in args {
        if arg == "--new" || arg.starts_with("--new=") {
            inject_auto_into_block(&mut block, &auto_arg);
            out.append(&mut block);
            out.push(arg);
        } else {
            block.push(arg);
        }
    }
    inject_auto_into_block(&mut block, &auto_arg);
    out.append(&mut block);
    out
}

fn inject_auto_into_block(block: &mut Vec<String>, auto_arg: &str) {
    if block.iter().any(|a| a.starts_with("--template=") || a.starts_with("--hostlist-auto=")) {
        return;
    }
    let is_tcp = block.iter().any(|a| a.starts_with("--filter-tcp="));
    let has_general = block.iter().any(|a| {
        a.strip_prefix("--hostlist=")
            .map_or(false, |v| v.rsplit('/').next() == Some("list-general.txt"))
    });
    if !is_tcp || !has_general {
        return;
    }
    let insert_at = block
        .iter()
        .rposition(|a| a.starts_with("--hostlist-exclude=") || a.starts_with("--import="))
        .map(|i| i + 1)
        .or_else(|| {
            block
                .iter()
                .rposition(|a| a.starts_with("--hostlist="))
                .map(|i| i + 1)
        });
    if let Some(at) = insert_at {
        block.insert(at, auto_arg.to_string());
    }
}

fn build_ru_ultimate_args(auto_path: Option<&str>) -> Vec<String> {
    let mut args = vec![
        format!("--wf-tcp-out={DEFAULT_WF_TCP}"),
        format!("--wf-udp-out={DEFAULT_WF_UDP}"),
        s("--lua-init=@zapret-lib.lua"),
        s("--lua-init=@zapret-antidpi.lua"),
        s("--blob=quic_google:@quic_initial_www_google_com.bin"),
        s("--blob=discord_udp:@ACTIVE_DISCORD_UDP.bin"),
        s("--blob=tls_google:@tls_clienthello_www_google_com.bin"),
        s("--blob=tls_max_ru:@tls_clienthello_max_ru.bin"),
        s("--blob=stun2:@stun2.bin"),
        s("--new=quic_youtube"),
        s("--filter-udp=443"),
        s("--hostlist=lists/list-general.txt"),
        s("--hostlist=lists/list-general-user.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--payload=quic_initial"),
        s("--lua-desync=fake:blob=quic_google:repeats=11"),
        s("--new=discord_voice"),
        s("--filter-udp=19294-19344,50000-65535"),
        s("--payload=all"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=discord_udp:repeats=6"),
        s("--new=discord_media"),
        format!("--filter-tcp={DEFAULT_WF_TCP}"),
        format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"),
        s("--payload=tls_client_hello"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=tls_google:repeats=8:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=681:seqovl_pattern=tls_google:tcp_ts=1000"),
        s("--new=youtube_4k"),
        s("--filter-tcp=443"),
        s("--hostlist=lists/list-google.txt"),
        s("--payload=tls_client_hello"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=tls_google:repeats=8:tcp_ts=1000:ip_id=zero"),
        s("--lua-desync=multisplit:pos=2:seqovl=681:seqovl_pattern=tls_google:tcp_ts=1000:ip_id=zero"),
        s("--new=general_https"),
        s("--filter-tcp=80,443"),
        s("--hostlist=lists/list-general.txt"),
        s("--hostlist=lists/list-general-user.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--payload=tls_client_hello"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=tls_max_ru:repeats=8:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=664:seqovl_pattern=tls_max_ru:tcp_ts=1000"),
        s("--new=general_http"),
        s("--filter-tcp=80"),
        s("--hostlist=lists/list-general.txt"),
        s("--payload=http_req"),
        s("--lua-desync=fake:blob=tls_max_ru:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=664:seqovl_pattern=tls_max_ru:tcp_ts=1000"),
        s("--new=ipset_fallback"),
        s("--filter-tcp=80,443,8443"),
        s("--ipset=lists/ipset-all.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--payload=tls_client_hello"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=tls_max_ru:repeats=8:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=664:seqovl_pattern=tls_max_ru:tcp_ts=1000"),
    ];

    if let Some(auto) = auto_path {
        let auto_arg = format!("--hostlist-auto={auto}");
        insert_after_in_section(
            &mut args,
            "general_https",
            "--hostlist-exclude=lists/list-exclude.txt",
            &[
                s("--hostlist-exclude=lists/list-exclude-user.txt"),
                auto_arg.clone(),
            ],
        );
        insert_after_in_section(
            &mut args,
            "general_http",
            "--hostlist=lists/list-general.txt",
            &[
                s("--hostlist-exclude=lists/list-exclude.txt"),
                s("--hostlist-exclude=lists/list-exclude-user.txt"),
                auto_arg,
            ],
        );
    }

    args
}

fn insert_after_in_section(
    args: &mut Vec<String>,
    section: &str,
    anchor: &str,
    new_lines: &[String],
) {
    let marker = format!("--new={section}");
    let Some(start) = args.iter().position(|a| a == &marker) else {
        return;
    };
    let end = args
        .iter()
        .skip(start + 1)
        .position(|a| a.starts_with("--new="))
        .map(|p| start + 1 + p)
        .unwrap_or(args.len());
    if let Some(rel) = args[start..end].iter().position(|a| a == anchor) {
        let at = start + rel + 1;
        for (i, line) in new_lines.iter().enumerate() {
            args.insert(at + i, line.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flowseal_alt_matches_active_features() {
        let args = build_flowseal_args(
            "flowseal-alt",
            SplitTunnelMode::Full,
            "1024-65535",
            "1024-65535",
            Some("D:/zapret-lite/bin/lists/list-auto.txt"),
        );
        assert!(args.iter().any(|a| a == "--wf-tcp=80,443,2053,2083,2087,2096,8443"));
        assert_eq!(
            args.iter().filter(|a| a.starts_with("--hostlist-auto=")).count(),
            1
        );
    }

    #[test]
    fn resolve_template_handles_modes_and_preserves_templates() {
        let tpl = vec![
            s("--wf-tcp-out=80,443,{{GAME_TCP}}"),
            s("--wf-udp-out=443,{{GAME_UDP}}"),
            s("--template=i"),
            s("--ipset-exclude=lists/ipset-exclude.txt"),
            s("--new"),
            s("--template=h"),
            s("--hostlist-exclude=lists/list-exclude.txt"),
            s("--import=i"),
            s("--new"),
            s("--filter-tcp=443"),
            s("--hostlist=lists/list-google.txt"),
            s("--new"),
            s("--filter-tcp=80,443"),
            s("--hostlist=lists/list-general.txt"),
            s("--import=h"),
            s("--new"),
            s("--filter-tcp={{GAME_TCP}}"),
            s("--ipset=lists/ipset-all.txt"),
        ];

        let full = resolve_template_args(&tpl, SplitTunnelMode::Full, "27000-27050", "3478", Some("D:/a.txt"));
        assert_eq!(full[0], "--wf-tcp-out=80,443");
        assert!(full.iter().any(|a| a == "--template=i"));
        assert!(full.iter().any(|a| a == "--hostlist-auto=D:/a.txt"));
        assert!(!full.iter().any(|a| a.contains("27000")));

        let strict = resolve_template_args(&tpl, SplitTunnelMode::Strict, "27000-27050", "3478", Some("D:/a.txt"));
        assert!(strict.iter().any(|a| a == "--template=h"));
        assert!(strict.iter().any(|a| a == "--hostlist=lists/list-google.txt"));
        assert!(!strict.iter().any(|a| a.contains("list-general.txt")));
        assert!(!strict.iter().any(|a| a.contains("--hostlist-auto=")));

        let game = resolve_template_args(&tpl, SplitTunnelMode::GameMode, "27000-27050", "3478", None);
        assert_eq!(game[0], "--wf-tcp-out=80,443,27000-27050");
        assert!(game.iter().any(|a| a == "--filter-tcp=27000-27050"));
    }
}
