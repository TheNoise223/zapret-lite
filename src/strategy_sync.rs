use crate::strategies::{
    reload_registry, registry_path, EngineKind, RegistryEntry, StrategyRegistry, StrategySource,
    DISCORD_MEDIA_DOMAINS, TOKEN_GAME_TCP, TOKEN_GAME_UDP,
};
use crate::win32::{system32, CREATE_NO_WINDOW};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FLOWSEAL_V1_TAR: &str =
    "https://codeload.github.com/Flowseal/zapret-discord-youtube/tar.gz/refs/heads/zapret1";
const FLOWSEAL_V2_TAR: &str =
    "https://codeload.github.com/Flowseal/zapret-discord-youtube/tar.gz/refs/heads/main";
const KINLAY0_V2_TAR: &str =
    "https://codeload.github.com/kinlay0/zapret2-discord-youtube-strats/tar.gz/refs/heads/main";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub flowseal_v1: usize,
    pub flowseal_v2: usize,
    pub kinlay0_v2: usize,
    pub zapret2_lua: usize,
    pub total: usize,
    pub assets_copied: usize,
    pub skipped: Vec<String>,
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn slugify(stem: &str) -> String {
    let inner = stem
        .strip_prefix("general (")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(stem);
    let mut out = String::with_capacity(inner.len());
    let mut prev_dash = false;
    for c in inner.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

fn display_name(prefix: &str, stem: &str) -> String {
    let short = stem
        .strip_prefix("general (")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(if stem.eq_ignore_ascii_case("general") {
            "General"
        } else {
            stem
        });
    format!("{prefix}: {short}")
}

/// Tokenizes a Windows command-line fragment, unquoting `"..."` segments inside args
/// (e.g. `--hostlist="%LISTS%foo.txt"` -> `--hostlist=%LISTS%foo.txt`).
fn tokenize_cmd(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;

    for ch in line.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    tokens.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        tokens.push(cur);
    }
    tokens
}

/// Parses a Flowseal or kinlay0 `general*.bat` file into clean argument tokens.
/// Supports `^` line continuations including blank lines after `^` (used by Flowseal v2).
pub fn parse_bat_strategy(raw: &str, engine: EngineKind) -> Result<Vec<String>, String> {
    let text = raw.trim_start_matches('\u{FEFF}');
    let mut logical_lines: Vec<String> = Vec::new();
    let mut buf = String::new();
    let mut continuing = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !continuing {
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("::") || lower.starts_with("rem ") {
                continue;
            }
        }
        if let Some(before) = trimmed.strip_suffix('^') {
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(before.trim_end());
            continuing = true;
        } else {
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(trimmed);
            logical_lines.push(std::mem::take(&mut buf));
            continuing = false;
        }
    }
    if !buf.is_empty() {
        logical_lines.push(buf);
    }

    let needle = engine.exe_name().to_ascii_lowercase();
    let cmd_line = logical_lines
        .iter()
        .find(|l| {
            let ll = l.to_ascii_lowercase();
            ll.contains(&needle) && (ll.contains("--wf-") || ll.contains("--filter-") || ll.contains("--lua-init"))
        })
        .ok_or_else(|| format!("Не найдена команда запуска {}", engine.exe_name()))?;

    // Find the end of the exe token (e.g. `"%BIN%winws2.exe"` or `winws.exe`).
    let lower = cmd_line.to_ascii_lowercase();
    let pos = lower
        .find(&needle)
        .ok_or_else(|| "exe token missing".to_string())?;
    let mut rest = &cmd_line[pos + needle.len()..];
    if let Some(stripped) = rest.strip_prefix('"') {
        rest = stripped;
    }

    let mut args = Vec::new();
    for tok in tokenize_cmd(rest.trim()) {
        if tok == "%YoutubeWSOptions%" || tok == "%YoutubeWSProfile%" {
            continue;
        }
        let replaced = tok
            .replace("%BIN%", "")
            .replace("%LUA%", "")
            .replace("%LISTS%", "lists/")
            .replace("%GameFilterTCP%", TOKEN_GAME_TCP)
            .replace("%GameFilterUDP%", TOKEN_GAME_UDP)
            .replace("..\\lists\\", "lists/")
            .replace("../lists/", "lists/")
            .replace("..\\lua\\", "")
            .replace("../lua/", "")
            .replace('\\', "/");

        let cleaned = replaced
            .replace("@\"", "@")
            .replace("^!", "!")
            .trim()
            .to_string();
        if !cleaned.is_empty() {
            args.push(cleaned);
        }
    }

    if args.is_empty() {
        return Err("Пустой список аргументов".to_string());
    }
    Ok(args)
}

fn collect_bat_entries(
    dir: &Path,
    source: StrategySource,
    engine: EngineKind,
    id_prefix: &str,
    name_prefix: &str,
    skipped: &mut Vec<String>,
) -> Vec<RegistryEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|x| x.to_str())
                    .map_or(false, |x| x.eq_ignore_ascii_case("bat"))
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map_or(false, |n| n.to_ascii_lowercase().starts_with("general"))
        })
        .collect();
    files.sort();

    let mut entries = Vec::new();
    for path in files {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");
        let slug = slugify(stem);
        let id = format!("{id_prefix}:{slug}");
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                skipped.push(format!("{stem}: {e}"));
                continue;
            }
        };
        match parse_bat_strategy(&raw, engine) {
            Ok(args) => entries.push(RegistryEntry {
                id,
                name: display_name(name_prefix, stem),
                description: format!("Импортировано из {stem}.bat ({})", source.label()),
                engine,
                source,
                args,
            }),
            Err(e) => skipped.push(format!("{id_prefix}/{stem}: {e}")),
        }
    }
    entries
}

fn build_lua_preset_entries(bin_dir: &Path) -> Vec<RegistryEntry> {
    const EXCLUDE: &[&str] = &[
        "zapret-lib.lua",
        "zapret-antidpi.lua",
        "zapret-auto.lua",
        "zapret-obfs.lua",
        "zapret-pcap.lua",
        "zapret-tests.lua",
        "blobs.lua",
        "fake-switch.lua",
        "quic-upgrade.lua",
        "wssize-compensate.lua",
        "wssize-retry.lua",
    ];
    let presets: &[(&str, &str, &str, bool)] = &[
        ("zapret-antidpi.lua", "antidpi", "Универсальный Lua (antidpi)", false),
        ("zapret-yt4k.lua", "yt4k", "YouTube 4K Lua (yt4k)", false),
        ("zapret-discord-light.lua", "discord-light", "Discord Light Lua", false),
        ("zapret-extsplit.lua", "extsplit", "ExtSplit Lua", false),
        ("zapret-firstbyte.lua", "firstbyte", "FirstByte Lua", false),
        ("zapret-ipfrag.lua", "ipfrag", "IP Fragmentation Lua", false),
        ("zapret-sites-light.lua", "sites-light", "Sites Light Lua", false),
        ("zapret-syndata.lua", "syndata", "SynData Lua", true),
        ("zapret-tspu-max.lua", "tspu-max", "TSPU Max Lua", false),
    ];

    let mut out = Vec::new();
    for &(file, slug, label, syndata) in presets {
        if !bin_dir.join(file).is_file() || EXCLUDE.iter().any(|&x| x == file && file != "zapret-antidpi.lua") {
            continue;
        }
        let mut args = vec![
            format!("--wf-tcp-out=80,443,2053,2083,2087,2096,8443,{TOKEN_GAME_TCP}"),
            format!("--wf-udp-out=443,19294-19344,50000-65535,{TOKEN_GAME_UDP}"),
            "--blob=discord_udp:@ACTIVE_DISCORD_UDP.bin".into(),
            "--blob=quic_google:@quic_initial_www_google_com.bin".into(),
            "--blob=game_udp:@ACTIVE_GAME_UDP.bin".into(),
            "--lua-init=@zapret-lib.lua".into(),
            "--lua-init=@zapret-antidpi.lua".into(),
        ];
        if file != "zapret-antidpi.lua" {
            args.push(format!("--lua-init=@{file}"));
        }

        // General TCP block (dropped cleanly in Strict mode by resolve_template_args).
        args.push("--new=general_tcp".into());
        args.push("--filter-tcp=80,443,2053,2083,2087,2096,8443".into());
        args.push("--hostlist=lists/list-general.txt".into());
        args.push("--hostlist=lists/list-general-user.txt".into());
        args.push("--hostlist=lists/list-google.txt".into());
        args.push("--hostlist-exclude=lists/list-exclude.txt".into());
        args.push("--hostlist-exclude=lists/list-exclude-user.txt".into());
        if syndata {
            args.push("--lua-desync=syndata:blob=fake_default_tls:tcp_md5:tls_mod=rnd,rndsni,dupsid".into());
        }
        args.push("--payload=tls_client_hello".into());
        args.push("--lua-desync=fake:blob=fake_default_tls:tcp_md5:tls_mod=rnd,rndsni,dupsid".into());
        args.push("--payload=http_req".into());
        args.push("--lua-desync=fake:blob=fake_default_http:tcp_md5".into());
        args.push("--payload=tls_client_hello,http_req".into());
        args.push("--lua-desync=multisplit:pos=2:seqovl=5:seqovl_pattern=0x1603030000".into());

        // Discord TCP (kept in Strict mode).
        args.push("--new=discord_tcp".into());
        args.push("--filter-tcp=443".into());
        args.push(format!("--hostlist-domains={DISCORD_MEDIA_DOMAINS}"));
        if syndata {
            args.push("--lua-desync=syndata:blob=fake_default_tls:tcp_md5:tls_mod=rnd,rndsni,dupsid".into());
        }
        args.push("--payload=tls_client_hello".into());
        args.push("--lua-desync=fake:blob=fake_default_tls:tcp_md5:tls_mod=rnd,rndsni,dupsid".into());
        args.push("--lua-desync=multisplit:pos=2:seqovl=5:seqovl_pattern=0x1603030000".into());

        // Google / YouTube TCP (kept in Strict mode).
        args.push("--new=google_tcp".into());
        args.push("--filter-tcp=443".into());
        args.push("--hostlist=lists/list-google.txt".into());
        if syndata {
            args.push("--lua-desync=syndata:blob=fake_default_tls:tcp_md5:tls_mod=rnd,rndsni,dupsid".into());
        }
        args.push("--payload=tls_client_hello".into());
        args.push("--lua-desync=fake:blob=fake_default_tls:tcp_md5:tls_mod=rnd,rndsni,dupsid".into());
        args.push("--lua-desync=multisplit:pos=2:seqovl=5:seqovl_pattern=0x1603030000".into());

        // QUIC YouTube/general & Discord UDP.
        args.push("--new=quic_udp".into());
        args.push("--filter-udp=443".into());
        args.push("--hostlist=lists/list-google.txt".into());
        args.push("--payload=quic_initial".into());
        args.push("--lua-desync=fake:blob=quic_google:repeats=6".into());

        args.push("--new=discord_udp".into());
        args.push("--filter-udp=19294-19344,50000-65535".into());
        args.push("--payload=all".into());
        args.push("--out-range=n1-n4".into());
        args.push("--lua-desync=fake:blob=discord_udp:repeats=6".into());

        // Game UDP section (only in GameMode).
        args.push("--new=game_udp".into());
        args.push(format!("--filter-udp={TOKEN_GAME_UDP}"));
        args.push("--ipset=lists/ipset-all.txt".into());
        args.push("--ipset-exclude=lists/ipset-exclude.txt".into());
        args.push("--ipset-exclude=lists/ipset-exclude-user.txt".into());
        args.push("--payload=all".into());
        args.push("--out-range=n1-n3".into());
        args.push("--lua-desync=fake:blob=game_udp:repeats=12".into());

        out.push(RegistryEntry {
            id: format!("zapret2:{slug}"),
            name: format!("zapret2 Lua: {label}"),
            description: format!("Локальный скрипт {file} (winws2)"),
            engine: EngineKind::Winws2,
            source: StrategySource::Zapret2Lua,
            args,
        });
    }
    out
}

fn copy_missing_assets(repo_dir: &Path, dst_bin: &Path, overwrite_lua_helpers: bool) -> usize {
    let mut copied = 0;
    let bin_dir = repo_dir.join("bin");
    if bin_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&bin_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|x| x.to_str())
                        .map_or(false, |x| x.eq_ignore_ascii_case("bin"))
                {
                    let target = dst_bin.join(p.file_name().unwrap());
                    if !target.exists() && fs::copy(&p, &target).is_ok() {
                        copied += 1;
                    }
                }
            }
        }
    }
    let lua_dir = repo_dir.join("lua");
    if lua_dir.is_dir() {
        let helpers = [
            "blobs.lua",
            "fake-switch.lua",
            "quic-upgrade.lua",
            "wssize-compensate.lua",
            "wssize-retry.lua",
        ];
        for h in helpers {
            let src = lua_dir.join(h);
            let dst = dst_bin.join(h);
            if src.is_file() && (overwrite_lua_helpers || !dst.exists()) && fs::copy(&src, &dst).is_ok() {
                copied += 1;
            }
        }
    }
    copied
}

fn save_registry(root: &Path, entries: Vec<RegistryEntry>) -> Result<(), String> {
    let path = registry_path(root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create strategies dir: {e}"))?;
    }
    let reg = StrategyRegistry {
        updated_at_epoch: now_epoch(),
        entries,
    };
    let json = serde_json::to_string_pretty(&reg).map_err(|e| format!("serialize registry: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{json}\n")).map_err(|e| format!("write temp registry: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("replace registry.json: {e}"))?;
    reload_registry(root);
    Ok(())
}

/// Syncs strategies from already-present local directories (used offline and in tests).
pub fn sync_from_local_dirs(
    root: &Path,
    flowseal_v1_dir: Option<&Path>,
    flowseal_v2_dir: Option<&Path>,
    kinlay0_v2_dir: Option<&Path>,
) -> Result<SyncReport, String> {
    let dst_bin = root.join("bin");
    let mut skipped = Vec::new();
    let mut assets_copied = 0;

    let mut v1 = Vec::new();
    if let Some(d) = flowseal_v1_dir {
        assets_copied += copy_missing_assets(d, &dst_bin, false);
        v1 = collect_bat_entries(
            d,
            StrategySource::FlowsealV1,
            EngineKind::Winws,
            "flowseal-v1",
            "Flowseal v1",
            &mut skipped,
        );
    }

    let mut v2 = Vec::new();
    if let Some(d) = flowseal_v2_dir {
        assets_copied += copy_missing_assets(d, &dst_bin, false);
        v2 = collect_bat_entries(
            d,
            StrategySource::FlowsealV2,
            EngineKind::Winws2,
            "flowseal-v2",
            "Flowseal v2",
            &mut skipped,
        );
    }

    let mut k2 = Vec::new();
    if let Some(d) = kinlay0_v2_dir {
        // kinlay0 blobs.lua is a superset of Flowseal's blobs.lua.
        assets_copied += copy_missing_assets(d, &dst_bin, true);
        k2 = collect_bat_entries(
            d,
            StrategySource::Kinlay0,
            EngineKind::Winws2,
            "kinlay0",
            "kinlay0",
            &mut skipped,
        );
    }

    let lua = build_lua_preset_entries(&dst_bin);

    let report = SyncReport {
        flowseal_v1: v1.len(),
        flowseal_v2: v2.len(),
        kinlay0_v2: k2.len(),
        zapret2_lua: lua.len(),
        total: v1.len() + v2.len() + k2.len() + lua.len(),
        assets_copied,
        skipped,
    };

    let mut all = Vec::with_capacity(report.total);
    all.extend(v1);
    all.extend(v2);
    all.extend(k2);
    all.extend(lua);

    save_registry(root, all)?;
    Ok(report)
}

fn download_and_extract_tar_gz(url: &str, dest_dir: &Path) -> Result<PathBuf, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .timeout(Duration::from_secs(60))
        .user_agent("zapret-lite/0.1")
        .build();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("download {url}: {e}"))?;
    let archive = dest_dir.with_extension("tar.gz");
    let mut reader = resp.into_reader();
    let mut file = fs::File::create(&archive).map_err(|e| format!("create archive: {e}"))?;
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("save archive: {e}"))?;
    file.flush().map_err(|e| format!("flush archive: {e}"))?;
    drop(file);

    fs::create_dir_all(dest_dir).map_err(|e| format!("create extract dir: {e}"))?;
    let out = Command::new(system32("tar.exe"))
        .args([
            "-xzf",
            &archive.to_string_lossy(),
            "-C",
            &dest_dir.to_string_lossy(),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("run tar.exe: {e}"))?;
    let _ = fs::remove_file(&archive);
    if !out.status.success() {
        return Err(format!(
            "tar.exe error: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    // GitHub tarballs unpack into a single top-level `<repo>-<ref>` directory.
    let top = fs::read_dir(dest_dir)
        .map_err(|e| format!("read extract dir: {e}"))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .ok_or_else(|| "Пустой архив GitHub".to_string())?;
    Ok(top)
}

/// Fetches latest strategies from Flowseal (zapret1 + main) and kinlay0 (main) directly from GitHub.
pub fn sync_from_github(root: &Path) -> Result<SyncReport, String> {
    let tmp = std::env::temp_dir().join(format!("zapret_lite_sync_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(|e| format!("create temp dir: {e}"))?;

    let v1_dir = download_and_extract_tar_gz(FLOWSEAL_V1_TAR, &tmp.join("flowseal_v1"));
    let v2_dir = download_and_extract_tar_gz(FLOWSEAL_V2_TAR, &tmp.join("flowseal_v2"));
    let k2_dir = download_and_extract_tar_gz(KINLAY0_V2_TAR, &tmp.join("kinlay0_v2"));

    let res = if v1_dir.is_err() && v2_dir.is_err() && k2_dir.is_err() {
        Err(format!(
            "Не удалось скачать ни один репозиторий: {:?} | {:?} | {:?}",
            v1_dir.err(),
            v2_dir.err(),
            k2_dir.err()
        ))
    } else {
        sync_from_local_dirs(
            root,
            v1_dir.as_deref().ok(),
            v2_dir.as_deref().ok(),
            k2_dir.as_deref().ok(),
        )
    };

    let _ = fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flowseal_v2_bat_with_blank_lines_and_quotes() {
        let sample = r#"@echo off
chcp 65001 > nul
set "BIN=%~dp0bin\"
set "LISTS=%~dp0lists\"
set "LUA=%~dp0lua\"
start "zapret: %~n0" /min "%BIN%winws2.exe" --wf-tcp-out=80,443,%GameFilterTCP% %YoutubeWSOptions% ^

--lua-init=@"%LUA%blobs.lua" ^
--template=i ^
--ipset-exclude="%LISTS%ipset-exclude.txt" ^
--new ^

%YoutubeWSProfile% ^
--name="Domain Quic" ^
--filter-udp=443 ^
--hostlist="%LISTS%list-general.txt" ^
--lua-desync=fake:blob=quic_google2:repeats=4
"#;
        let args = parse_bat_strategy(sample, EngineKind::Winws2).unwrap();
        assert_eq!(args[0], "--wf-tcp-out=80,443,{{GAME_TCP}}");
        assert!(args.iter().any(|a| a == "--lua-init=@blobs.lua"));
        assert!(args.iter().any(|a| a == "--ipset-exclude=lists/ipset-exclude.txt"));
        assert!(args.iter().any(|a| a == "--name=Domain Quic"));
        assert!(args.iter().any(|a| a == "--hostlist=lists/list-general.txt"));
        assert!(!args.iter().any(|a| a.contains("YoutubeWS")));
    }

    #[test]
    fn parses_flowseal_v1_bat_cleanly() {
        let sample = r#"@echo off
start "zapret" /min "%BIN%winws.exe" --wf-tcp=80,443,%GameFilterTCP% --wf-udp=443,%GameFilterUDP% ^
--filter-udp=443 --hostlist="%LISTS%list-general.txt" --dpi-desync=fake --dpi-desync-fake-tls=^! --dpi-desync-fake-quic="%BIN%quic_initial_www_google_com.bin"
"#;
        let args = parse_bat_strategy(sample, EngineKind::Winws).unwrap();
        assert_eq!(args[0], "--wf-tcp=80,443,{{GAME_TCP}}");
        assert!(args.iter().any(|a| a == "--dpi-desync-fake-tls=!"));
        assert!(args.iter().any(|a| a == "--dpi-desync-fake-quic=quic_initial_www_google_com.bin"));
    }
}
