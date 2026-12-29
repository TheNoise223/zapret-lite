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
            Self::Builtin => crate::i18n::tr("Встроенные", "Built-in"),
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
            description: crate::i18n::tr(
                "Основной рабочий пресет (активен в текущем конфиге zapret2).",
                "Primary working preset (active in the default zapret2 config).",
            )
            .into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-alt11".into(),
            name: "Flowseal ALT11 (seqovl=681)".into(),
            description: crate::i18n::tr(
                "Усиленный вариант для YouTube 4K и Discord (repeats=11).",
                "Stronger variant for YouTube 4K and Discord (repeats=11).",
            )
            .into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-general".into(),
            name: "Flowseal General (multisplit)".into(),
            description: crate::i18n::tr(
                "Мягкий режим без фейковых пакетов.",
                "Gentle mode without fake packets.",
            )
            .into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-fake-tls-auto".into(),
            name: "Flowseal Fake TLS Auto".into(),
            description: crate::i18n::tr(
                "badseq + fake ClientHello (часто хорошо подходит для игр).",
                "badseq + fake ClientHello (often works well for games).",
            )
            .into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "flowseal-simple-fake".into(),
            name: "Flowseal Simple Fake".into(),
            description: crate::i18n::tr(
                "Упрощённый пресет с hostfakesplit для Google.",
                "Simplified preset with hostfakesplit for Google.",
            )
            .into(),
            engine: EngineKind::Winws,
            source: StrategySource::Builtin,
        },
        StrategyMeta {
            id: "zapret2-ru-ultimate".into(),
            name: "zapret2 RU Ultimate (Lua)".into(),
            description: crate::i18n::tr(
                "Флагманский профиль на ядре winws2 с Lua-десинхронизацией.",
                "Flagship winws2 profile with Lua desynchronization.",
            )
            .into(),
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

/// Counts total unique strategies (built-in + cached registry) without cloning entries.
pub fn count(root: &Path) -> usize {
    let builtins = builtin_strategies();
    with_registry(root, |reg| {
        let extra = reg
            .entries
            .iter()
            .filter(|e| !builtins.iter().any(|b| b.id == e.id))
            .count();
        builtins.len() + extra
    })
}

pub fn find_in(root: &Path, id: &str) -> Option<StrategyMeta> {
    if let Some(m) = builtin_strategies().into_iter().find(|s| s.id == id) {
        return Some(m);
    }
    with_registry(root, |reg| {
        reg.entries.iter().find(|e| e.id == id).map(|e| StrategyMeta {
            id: e.id.clone(),
            name: e.name.clone(),
            description: e.description.clone(),
            engine: e.engine,
            source: e.source,
        })
    })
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
    let has_preset_domains = has_nonempty_list(&bin_dir, "presets-exclude-generated.txt");
    let has_preset_ipsets = has_nonempty_list(&bin_dir, "presets-ipset-exclude-generated.txt");

    let (engine, raw_args) = if is_builtin(&settings.strategy_id) {
        let eng = if settings.strategy_id == "zapret2-ru-ultimate" {
            EngineKind::Winws2
        } else {
            EngineKind::Winws
        };
        let built = if eng == EngineKind::Winws2 {
            build_ru_ultimate_args(settings.split_tunnel_mode, auto_path.as_deref())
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

    let args = normalize_engine_args(raw_args, engine, has_preset_domains, has_preset_ipsets);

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

fn has_nonempty_list(bin_dir: &Path, filename: &str) -> bool {
    let path = bin_dir.join("lists").join(filename);
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    raw.lines()
        .map(str::trim)
        .any(|l| !l.is_empty() && !l.starts_with('#'))
}

fn is_block_start_arg(arg: &str) -> bool {
    arg.starts_with("--template=")
        || arg.starts_with("--name=")
        || arg.starts_with("--filter-tcp=")
        || arg.starts_with("--filter-udp=")
        || arg.starts_with("--filter-l3=")
        || arg.starts_with("--filter-l7=")
        || arg.starts_with("--hostlist=")
        || arg.starts_with("--hostlist-domains=")
        || arg.starts_with("--ipset=")
}

/// Splits engine CLI args into global prefix flags and profile/template blocks.
/// Each block carries its optional `--new` / `--new=<name>` separator.
fn split_prefix_and_blocks(args: &[String]) -> (Vec<String>, Vec<(Option<String>, Vec<String>)>) {
    let mut prefix = Vec::new();
    let mut blocks: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut in_blocks = false;
    let mut cur_sep: Option<String> = None;
    let mut cur_block: Vec<String> = Vec::new();

    for raw in args {
        if raw == "--new" || raw.starts_with("--new=") {
            if in_blocks && (!cur_block.is_empty() || cur_sep.is_some()) {
                blocks.push((cur_sep.take(), std::mem::take(&mut cur_block)));
            }
            in_blocks = true;
            cur_sep = Some(raw.clone());
        } else if !in_blocks {
            if is_block_start_arg(raw) {
                in_blocks = true;
                cur_sep = None;
                cur_block.push(raw.clone());
            } else {
                prefix.push(raw.clone());
            }
        } else {
            cur_block.push(raw.clone());
        }
    }

    if in_blocks && (!cur_block.is_empty() || cur_sep.is_some()) {
        blocks.push((cur_sep, cur_block));
    }

    (prefix, blocks)
}

fn reassemble_prefix_and_blocks(
    prefix: Vec<String>,
    blocks: Vec<(Option<String>, Vec<String>)>,
) -> Vec<String> {
    let mut out = prefix;
    let mut emitted_any = false;
    for (sep, block) in blocks {
        if block.is_empty() {
            continue;
        }
        if emitted_any {
            out.push(sep.unwrap_or_else(|| s("--new")));
        } else if let Some(sep_str) = sep {
            if sep_str.starts_with("--new=") {
                out.push(sep_str);
            }
        }
        emitted_any = true;
        out.extend(block);
    }
    out
}

fn ensure_flag_in_block(block: &mut Vec<String>, flag: &str, after_prefixes: &[&str]) {
    if block.iter().any(|a| a == flag) {
        return;
    }
    let insert_at = block
        .iter()
        .rposition(|a| after_prefixes.iter().any(|p| a.starts_with(p)))
        .map(|i| i + 1)
        .unwrap_or(block.len());
    block.insert(insert_at, flag.to_string());
}

fn is_non_quic_udp_only_ipset_block(block: &[String]) -> bool {
    let has_tcp = block.iter().any(|a| a.starts_with("--filter-tcp="));
    let has_general = block.iter().any(|a| a.contains("list-general.txt"));
    let has_ipset = block.iter().any(|a| a.contains("ipset-all.txt"));
    if has_tcp || has_general || !has_ipset {
        return false;
    }
    block.iter().any(|a| {
        a.strip_prefix("--filter-udp=")
            .map_or(false, |ports| ports.trim() != "443")
    })
}

/// Normalizes built arguments (both builtin and synced registry entries) so that:
/// 1. User and preset exclusions are never silently dropped on any `list-general.txt` or `ipset-all.txt` block.
/// 2. `winws2` `--template=i` / `--template=h` receive exclusions without duplicating them into importing blocks.
/// 3. Discord voice UDP blocks (`19294`) always carry `--filter-l7=discord,stun` and never match arbitrary UDP.
pub fn normalize_engine_args(
    args: Vec<String>,
    engine: EngineKind,
    has_preset_domains: bool,
    has_preset_ipsets: bool,
) -> Vec<String> {
    let (prefix, mut blocks) = split_prefix_and_blocks(&args);

    let has_tpl_i = blocks
        .iter()
        .any(|(_, b)| b.iter().any(|a| a == "--template=i"));
    let has_tpl_h = blocks
        .iter()
        .any(|(_, b)| b.iter().any(|a| a == "--template=h"));
    let tpl_h_imports_i = blocks.iter().any(|(_, b)| {
        b.iter().any(|a| a == "--template=h") && b.iter().any(|a| a == "--import=i")
    });

    const HOST_EXCL_BASE: &str = "--hostlist-exclude=lists/list-exclude.txt";
    const HOST_EXCL_USER: &str = "--hostlist-exclude=lists/list-exclude-user.txt";
    const HOST_EXCL_PRESETS: &str = "--hostlist-exclude=lists/presets-exclude-generated.txt";
    const IPSET_EXCL_BASE: &str = "--ipset-exclude=lists/ipset-exclude.txt";
    const IPSET_EXCL_USER: &str = "--ipset-exclude=lists/ipset-exclude-user.txt";
    const IPSET_EXCL_PRESETS: &str = "--ipset-exclude=lists/presets-ipset-exclude-generated.txt";

    for (_, block) in &mut blocks {
        let is_tpl_i = block.iter().any(|a| a == "--template=i");
        let is_tpl_h = block.iter().any(|a| a == "--template=h");
        let is_any_template = block.iter().any(|a| a.starts_with("--template="));

        if is_tpl_i {
            ensure_flag_in_block(block, IPSET_EXCL_BASE, &["--ipset-exclude=", "--template="]);
            ensure_flag_in_block(block, IPSET_EXCL_USER, &["--ipset-exclude=", "--template="]);
            if has_preset_ipsets {
                ensure_flag_in_block(
                    block,
                    IPSET_EXCL_PRESETS,
                    &["--ipset-exclude=", "--template="],
                );
            }
            continue;
        }
        if is_tpl_h {
            ensure_flag_in_block(
                block,
                HOST_EXCL_BASE,
                &["--hostlist-exclude=", "--template="],
            );
            ensure_flag_in_block(
                block,
                HOST_EXCL_USER,
                &["--hostlist-exclude=", "--template="],
            );
            if has_preset_domains {
                ensure_flag_in_block(
                    block,
                    HOST_EXCL_PRESETS,
                    &["--hostlist-exclude=", "--template="],
                );
            }
            continue;
        }
        if is_any_template {
            continue;
        }

        // 1. Harden Discord voice UDP blocks (ports containing 19294) against blind UDP capture.
        let has_discord_udp = block
            .iter()
            .any(|a| a.starts_with("--filter-udp=") && a.contains("19294"));
        if has_discord_udp {
            let l7_arg = block.iter().find(|a| a.starts_with("--filter-l7=")).cloned();
            let needs_l7_hardening = match l7_arg {
                None => true,
                Some(ref val) => val.contains("unknown"),
            };
            if needs_l7_hardening {
                block.retain(|a| !a.starts_with("--filter-l7="));
                ensure_flag_in_block(block, "--filter-l7=discord,stun", &["--filter-udp="]);
                match engine {
                    EngineKind::Winws => {
                        block.retain(|a| {
                            a != "--dpi-desync-any-protocol=1"
                                && !a.starts_with("--dpi-desync-fake-unknown-udp=")
                        });
                    }
                    EngineKind::Winws2 => {
                        for arg in block.iter_mut() {
                            if arg == "--payload=all" {
                                *arg = s("--payload=discord_ip_discovery,stun");
                            }
                        }
                    }
                }
            }
        }

        // 2. Ensure exclusions on every block that filters list-general.txt or ipset-all.txt.
        let targets_broad = block
            .iter()
            .any(|a| a.contains("list-general.txt") || a.contains("ipset-all.txt"));
        if !targets_broad {
            continue;
        }

        let imports_h = has_tpl_h && block.iter().any(|a| a == "--import=h");
        let imports_i = has_tpl_i
            && (block.iter().any(|a| a == "--import=i") || (imports_h && tpl_h_imports_i));
        let skip_hostlist_exclude = is_non_quic_udp_only_ipset_block(block);

        if !skip_hostlist_exclude && !imports_h {
            let anchors = &[
                "--hostlist-exclude=",
                "--hostlist=",
                "--ipset=",
                "--import=",
                "--filter-tcp=",
                "--filter-udp=",
            ];
            ensure_flag_in_block(block, HOST_EXCL_BASE, anchors);
            ensure_flag_in_block(block, HOST_EXCL_USER, anchors);
            if has_preset_domains {
                ensure_flag_in_block(block, HOST_EXCL_PRESETS, anchors);
            }
        }

        if !imports_i {
            let anchors = &[
                "--ipset-exclude=",
                "--hostlist-exclude=",
                "--ipset=",
                "--hostlist=",
                "--import=",
                "--filter-tcp=",
                "--filter-udp=",
            ];
            ensure_flag_in_block(block, IPSET_EXCL_BASE, anchors);
            ensure_flag_in_block(block, IPSET_EXCL_USER, anchors);
            if has_preset_ipsets {
                ensure_flag_in_block(block, IPSET_EXCL_PRESETS, anchors);
            }
        }
    }

    reassemble_prefix_and_blocks(prefix, blocks)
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
    let is_domains_only = mode == SplitTunnelMode::DomainsOnly;
    let game_tcp = sanitize_port_spec(game_filter_tcp);
    let game_udp = sanitize_port_spec(game_filter_udp);

    let (prefix, blocks) = split_prefix_and_blocks(template);

    // Substitute or strip {{GAME_TCP}} / {{GAME_UDP}} in global prefix.
    let resolved_prefix: Vec<String> = prefix
        .into_iter()
        .filter_map(|arg| substitute_game_tokens(&arg, is_game, &game_tcp, &game_udp))
        .collect();

    let mut kept_blocks: Vec<(Option<String>, Vec<String>)> = Vec::with_capacity(blocks.len());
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
        if is_domains_only && !is_template_def {
            let has_ipset_all = block.iter().any(|a| a.contains("ipset-all.txt"));
            if has_ipset_all {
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

        kept_blocks.push((sep, block));
    }

    let mut out = reassemble_prefix_and_blocks(resolved_prefix, kept_blocks);

    // Also allow auto_hostlist on single-block strategies (e.g. standalone Lua presets).
    if !is_strict && !out.iter().any(|a| a.starts_with("--hostlist-auto=")) {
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
        s("--filter-l7=discord,stun"),
        s("--dpi-desync=fake"),
        s("--dpi-desync-cutoff=n4"),
        s("--dpi-desync-fake-discord=ACTIVE_DISCORD_UDP.bin"),
        s("--dpi-desync-fake-stun=ACTIVE_DISCORD_UDP.bin"),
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
                s("--hostlist-exclude=lists/list-exclude.txt"),
                s("--hostlist-exclude=lists/list-exclude-user.txt"),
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

    if is_strict || mode == SplitTunnelMode::DomainsOnly {
        let drop_general = is_strict;
        let mut kept: Vec<String> = vec![wf_tcp, wf_udp];
        let mut first_block = true;
        for block in split_new_blocks(&args) {
            let should_drop = block.iter().any(|a| {
                a.contains("ipset-all.txt") || (drop_general && a.contains("list-general.txt"))
            });
            if !should_drop && !block.is_empty() {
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

fn build_ru_ultimate_args(mode: SplitTunnelMode, auto_path: Option<&str>) -> Vec<String> {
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
        s("--hostlist-exclude=lists/list-exclude-user.txt"),
        s("--ipset-exclude=lists/ipset-exclude.txt"),
        s("--ipset-exclude=lists/ipset-exclude-user.txt"),
        s("--payload=quic_initial"),
        s("--lua-desync=fake:blob=quic_google:repeats=11"),
        s("--new=discord_voice"),
        s("--filter-udp=19294-19344,50000-65535"),
        s("--filter-l7=discord,stun"),
        s("--payload=discord_ip_discovery,stun"),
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
        s("--hostlist-exclude=lists/list-exclude-user.txt"),
        s("--ipset-exclude=lists/ipset-exclude.txt"),
        s("--ipset-exclude=lists/ipset-exclude-user.txt"),
        s("--payload=tls_client_hello"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=tls_max_ru:repeats=8:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=664:seqovl_pattern=tls_max_ru:tcp_ts=1000"),
        s("--new=general_http"),
        s("--filter-tcp=80"),
        s("--hostlist=lists/list-general.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--hostlist-exclude=lists/list-exclude-user.txt"),
        s("--ipset-exclude=lists/ipset-exclude.txt"),
        s("--ipset-exclude=lists/ipset-exclude-user.txt"),
        s("--payload=http_req"),
        s("--lua-desync=fake:blob=tls_max_ru:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=664:seqovl_pattern=tls_max_ru:tcp_ts=1000"),
        s("--new=ipset_fallback"),
        s("--filter-tcp=80,443,8443"),
        s("--ipset=lists/ipset-all.txt"),
        s("--hostlist-exclude=lists/list-exclude.txt"),
        s("--hostlist-exclude=lists/list-exclude-user.txt"),
        s("--ipset-exclude=lists/ipset-exclude.txt"),
        s("--ipset-exclude=lists/ipset-exclude-user.txt"),
        s("--payload=tls_client_hello"),
        s("--out-range=n1-n4"),
        s("--lua-desync=fake:blob=tls_max_ru:repeats=8:tcp_ts=1000"),
        s("--lua-desync=multisplit:pos=2:seqovl=664:seqovl_pattern=tls_max_ru:tcp_ts=1000"),
    ];

    if let Some(auto) = auto_path {
        if mode != SplitTunnelMode::Strict {
            let auto_arg = format!("--hostlist-auto={auto}");
            insert_after_in_section(
                &mut args,
                "general_https",
                "--hostlist-exclude=lists/list-exclude-user.txt",
                &[auto_arg.clone()],
            );
            insert_after_in_section(
                &mut args,
                "general_http",
                "--hostlist-exclude=lists/list-exclude-user.txt",
                &[auto_arg],
            );
        }
    }

    if mode == SplitTunnelMode::Strict || mode == SplitTunnelMode::DomainsOnly {
        let drop_general = mode == SplitTunnelMode::Strict;
        let (prefix, blocks) = split_prefix_and_blocks(&args);
        let kept = blocks
            .into_iter()
            .filter(|(_, b)| {
                !b.iter().any(|a| {
                    a.contains("ipset-all.txt") || (drop_general && a.contains("list-general.txt"))
                })
            })
            .collect();
        args = reassemble_prefix_and_blocks(prefix, kept);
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

    #[test]
    fn all_builtin_and_registry_strategies_satisfy_exclusion_and_discord_l7_invariants() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let all = all_strategies(&root);
        assert!(
            all.len() >= 100,
            "Expected 6 builtin + 99 registry strategies, got {}",
            all.len()
        );

        for mode in [SplitTunnelMode::Full, SplitTunnelMode::GameMode] {
            for meta in &all {
                let settings = Settings {
                    strategy_id: meta.id.clone(),
                    split_tunnel_mode: mode,
                    auto_hostlist_enabled: false,
                    ..Settings::default()
                };
                let cmd = build_command(&root, &settings)
                    .unwrap_or_else(|e| panic!("build_command failed for {} ({:?}): {e}", meta.id, mode));
                let (_, blocks) = split_prefix_and_blocks(&cmd.args);

                let has_tpl_i = blocks
                    .iter()
                    .any(|(_, b)| b.iter().any(|a| a == "--template=i"));
                let has_tpl_h = blocks
                    .iter()
                    .any(|(_, b)| b.iter().any(|a| a == "--template=h"));
                let tpl_h_imports_i = blocks.iter().any(|(_, b)| {
                    b.iter().any(|a| a == "--template=h") && b.iter().any(|a| a == "--import=i")
                });

                if has_tpl_i {
                    let tpl_i = blocks
                        .iter()
                        .find(|(_, b)| b.iter().any(|a| a == "--template=i"))
                        .unwrap();
                    assert!(
                        tpl_i.1.iter().any(|a| a == "--ipset-exclude=lists/ipset-exclude.txt"),
                        "{}: --template=i missing base ipset-exclude",
                        meta.id
                    );
                    assert!(
                        tpl_i
                            .1
                            .iter()
                            .any(|a| a == "--ipset-exclude=lists/ipset-exclude-user.txt"),
                        "{}: --template=i missing user ipset-exclude",
                        meta.id
                    );
                }
                if has_tpl_h {
                    let tpl_h = blocks
                        .iter()
                        .find(|(_, b)| b.iter().any(|a| a == "--template=h"))
                        .unwrap();
                    assert!(
                        tpl_h
                            .1
                            .iter()
                            .any(|a| a == "--hostlist-exclude=lists/list-exclude.txt"),
                        "{}: --template=h missing base hostlist-exclude",
                        meta.id
                    );
                    assert!(
                        tpl_h
                            .1
                            .iter()
                            .any(|a| a == "--hostlist-exclude=lists/list-exclude-user.txt"),
                        "{}: --template=h missing user hostlist-exclude",
                        meta.id
                    );
                }

                for (_, b) in &blocks {
                    if b.iter().any(|a| a.starts_with("--template=")) {
                        continue;
                    }
                    if b.iter()
                        .any(|a| a.starts_with("--filter-udp=") && a.contains("19294"))
                    {
                        assert!(
                            b.iter().any(|a| a == "--filter-l7=discord,stun"),
                            "{} ({:?}): Discord UDP block missing --filter-l7=discord,stun: {:?}",
                            meta.id,
                            mode,
                            b
                        );
                        assert!(
                            !b.iter().any(|a| a == "--dpi-desync-any-protocol=1"),
                            "{} ({:?}): Discord UDP block still has --dpi-desync-any-protocol=1: {:?}",
                            meta.id,
                            mode,
                            b
                        );
                        assert!(
                            !b.iter().any(|a| a == "--payload=all"),
                            "{} ({:?}): Discord UDP block still has --payload=all: {:?}",
                            meta.id,
                            mode,
                            b
                        );
                    }

                    let broad = b
                        .iter()
                        .any(|a| a.contains("list-general.txt") || a.contains("ipset-all.txt"));
                    if !broad {
                        continue;
                    }

                    let imports_h = has_tpl_h && b.iter().any(|a| a == "--import=h");
                    let imports_i = has_tpl_i
                        && (b.iter().any(|a| a == "--import=i") || (imports_h && tpl_h_imports_i));

                    if !is_non_quic_udp_only_ipset_block(b) && !imports_h {
                        assert!(
                            b.iter()
                                .any(|a| a == "--hostlist-exclude=lists/list-exclude-user.txt"),
                            "{} ({:?}): broad block missing list-exclude-user.txt: {:?}",
                            meta.id,
                            mode,
                            b
                        );
                    }
                    if !imports_i {
                        assert!(
                            b.iter()
                                .any(|a| a == "--ipset-exclude=lists/ipset-exclude-user.txt"),
                            "{} ({:?}): broad block missing ipset-exclude-user.txt: {:?}",
                            meta.id,
                            mode,
                            b
                        );
                    }
                }
            }
        }

        // Verify zapret2-ru-ultimate specifically when auto_hostlist_enabled = false
        let ru_settings = Settings {
            strategy_id: "zapret2-ru-ultimate".into(),
            split_tunnel_mode: SplitTunnelMode::Full,
            auto_hostlist_enabled: false,
            ..Settings::default()
        };
        let ru_cmd = build_command(&root, &ru_settings).unwrap();
        assert!(
            ru_cmd
                .args
                .iter()
                .filter(|a| *a == "--hostlist-exclude=lists/list-exclude-user.txt")
                .count()
                >= 4,
            "zapret2-ru-ultimate should include list-exclude-user.txt on all 4 broad sections"
        );
        assert!(
            ru_cmd
                .args
                .iter()
                .filter(|a| *a == "--ipset-exclude=lists/ipset-exclude-user.txt")
                .count()
                >= 4,
            "zapret2-ru-ultimate should include ipset-exclude-user.txt on all 4 broad sections"
        );

        // Verify preset generated files are injected into templates without duplication
        let tpl_args = vec![
            s("--wf-tcp-out=80,443"),
            s("--template=i"),
            s("--ipset-exclude=lists/ipset-exclude.txt"),
            s("--new"),
            s("--template=h"),
            s("--hostlist-exclude=lists/list-exclude.txt"),
            s("--import=i"),
            s("--new"),
            s("--filter-tcp=80,443"),
            s("--hostlist=lists/list-general.txt"),
            s("--import=h"),
        ];
        let norm = normalize_engine_args(tpl_args, EngineKind::Winws2, true, true);
        assert_eq!(
            norm.iter()
                .filter(|a| *a == "--hostlist-exclude=lists/presets-exclude-generated.txt")
                .count(),
            1
        );
        assert_eq!(
            norm.iter()
                .filter(|a| *a == "--ipset-exclude=lists/presets-ipset-exclude-generated.txt")
                .count(),
            1
        );
    }

    #[test]
    fn domains_only_strips_ipset_all_and_game_blocks_but_keeps_domains_and_discord() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let all = all_strategies(&root);
        for meta in &all {
            let settings = Settings {
                strategy_id: meta.id.clone(),
                split_tunnel_mode: SplitTunnelMode::DomainsOnly,
                game_filter_tcp: "27000-27050".into(),
                game_filter_udp: "3478".into(),
                ..Settings::default()
            };
            let cmd = build_command(&root, &settings)
                .unwrap_or_else(|e| panic!("DomainsOnly failed for {}: {e}", meta.id));
            assert!(
                !cmd.args.iter().any(|a| a.contains("ipset-all.txt")),
                "{}: DomainsOnly must strip ipset-all.txt",
                meta.id
            );
            assert!(
                !cmd.args
                    .iter()
                    .any(|a| a.contains("27000-27050") || a.contains("3478") || a.contains("{{GAME_")),
                "{}: DomainsOnly must not contain game port filters",
                meta.id
            );
            let full_cmd = build_command(
                &root,
                &Settings {
                    strategy_id: meta.id.clone(),
                    split_tunnel_mode: SplitTunnelMode::Full,
                    ..Settings::default()
                },
            )
            .unwrap();
            assert!(
                cmd.args.iter().any(|a| a.contains("list-general.txt")),
                "{}: DomainsOnly must preserve list-general.txt",
                meta.id
            );
            if full_cmd.args.iter().any(|a| a.contains("list-google.txt")) {
                assert!(
                    cmd.args.iter().any(|a| a.contains("list-google.txt")),
                    "{}: DomainsOnly must preserve list-google.txt",
                    meta.id
                );
            }
            assert!(
                cmd.args
                    .iter()
                    .any(|a| a.contains("discord.media") || a.contains("19294")),
                "{}: DomainsOnly must preserve Discord blocks",
                meta.id
            );
        }
    }

    #[test]
    fn count_and_find_in_match_all_strategies() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let all = all_strategies(&root);
        assert_eq!(count(&root), all.len());
        for sample in [all.first(), all.get(all.len() / 2), all.last()] {
            if let Some(meta) = sample {
                let found = find_in(&root, &meta.id).expect("find_in must find strategy");
                assert_eq!(found.id, meta.id);
                assert_eq!(found.engine, meta.engine);
            }
        }
        assert!(find_in(&root, "non-existent-strategy-id-xyz").is_none());
    }
}
