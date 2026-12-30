use std::env;
use std::fs;
use std::path::PathBuf;

/// Minimal JSON string/bool extractor for the controlled `packaging/addons/catalog.json` format,
/// avoiding any extra crate dependency in the standalone installer packer.
fn extract_str(obj: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = obj.find(&needle)?;
    let rest = obj[pos + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            '"' => return Some(out),
            other => out.push(other),
        }
    }
    None
}

fn extract_bool(obj: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let pos = obj.find(&needle)?;
    let rest = obj[pos + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn split_addon_objects(json: &str) -> Vec<&str> {
    let Some(idx) = json.find("\"addons\"") else {
        panic!("catalog.json missing \"addons\" array");
    };
    let rest = &json[idx..];
    let Some(arr_start) = rest.find('[') else {
        panic!("catalog.json \"addons\" is not an array");
    };
    let bytes = rest[arr_start + 1..].as_bytes();
    let mut objs = Vec::new();
    let mut depth = 0i32;
    let mut start = None;
    let mut in_str = false;
    let mut esc = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start.take() {
                        objs.push(&rest[arr_start + 1 + s..=arr_start + 1 + i]);
                    }
                }
            }
            b']' if depth == 0 => break,
            _ => {}
        }
    }
    objs
}

fn main() {
    println!("cargo:rerun-if-changed=../addons/catalog.json");
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    let app_version = fs::read_to_string("../../Cargo.toml")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.trim().strip_prefix("version = \""))
                .and_then(|r| r.strip_suffix('"'))
                .map(|v| v.to_string())
        })
        .unwrap_or_else(|| "0.0.0".to_string());
    let catalog_path = PathBuf::from("../addons/catalog.json");
    let raw = fs::read_to_string(&catalog_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", catalog_path.display()));
    let repo = extract_str(&raw, "github_repo")
        .unwrap_or_else(|| "TheNoise223/zapret-lite".to_string());
    let objs = split_addon_objects(&raw);
    assert!(!objs.is_empty(), "catalog.json must declare at least one addon");

    let mut code = String::new();
    code.push_str(&format!("pub const GITHUB_REPO: &str = {repo:?};\n"));
    code.push_str(&format!("pub const APP_VERSION: &str = {app_version:?};\n"));
    code.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
    code.push_str("pub enum AddonKind { BinaryAddon, ConfigToggle }\n");
    code.push_str("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n");
    code.push_str("pub enum InstallMode { ReplaceCore, Sidecar, None }\n");
    code.push_str("#[derive(Debug, Clone, Copy)]\n");
    code.push_str("pub struct CatalogAddon {\n");
    code.push_str("    pub id: &'static str,\n");
    code.push_str("    pub title: &'static str,\n");
    code.push_str("    pub title_en: &'static str,\n");
    code.push_str("    pub description: &'static str,\n");
    code.push_str("    pub description_en: &'static str,\n");
    code.push_str("    pub kind: AddonKind,\n");
    code.push_str("    pub install_mode: InstallMode,\n");
    code.push_str("    pub setting_key: &'static str,\n");
    code.push_str("    pub asset: &'static str,\n");
    code.push_str("    pub default_enabled: bool,\n");
    code.push_str("}\n");
    code.push_str("pub const CATALOG_ADDONS: &[CatalogAddon] = &[\n");

    for obj in objs {
        let id = extract_str(obj, "id").expect("addon missing id");
        let title = extract_str(obj, "title").expect("addon missing title");
        let title_en = extract_str(obj, "title_en").unwrap_or_else(|| title.clone());
        let desc = extract_str(obj, "description").unwrap_or_default();
        let desc_en = extract_str(obj, "description_en").unwrap_or_else(|| desc.clone());
        let kind_s = extract_str(obj, "kind").expect("addon missing kind");
        let default_enabled = extract_bool(obj, "default_enabled").unwrap_or(false);
        let (kind, install_mode, setting_key, asset) = match kind_s.as_str() {
            "binary_addon" => {
                let mode = match extract_str(obj, "install_mode").as_deref() {
                    Some("replace_core") => "InstallMode::ReplaceCore",
                    Some("sidecar") => "InstallMode::Sidecar",
                    other => panic!("invalid install_mode for {id}: {other:?}"),
                };
                let asset = extract_str(obj, "asset").expect("binary_addon missing asset");
                ("AddonKind::BinaryAddon", mode, String::new(), asset)
            }
            "config_toggle" => {
                let key = extract_str(obj, "setting_key").expect("config_toggle missing setting_key");
                ("AddonKind::ConfigToggle", "InstallMode::None", key, String::new())
            }
            other => panic!("unknown addon kind for {id}: {other}"),
        };
        code.push_str(&format!(
            "    CatalogAddon {{ id: {id:?}, title: {title:?}, title_en: {title_en:?}, description: {desc:?}, description_en: {desc_en:?}, kind: {kind}, install_mode: {install_mode}, setting_key: {setting_key:?}, asset: {asset:?}, default_enabled: {default_enabled} }},\n"
        ));
    }
    code.push_str("];\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    fs::write(out_dir.join("addons_catalog.rs"), code).expect("write addons_catalog.rs");

    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=resources.rc");
        println!("cargo:rerun-if-changed=../../app.manifest");
        println!("cargo:rerun-if-changed=../../app.ico");
        println!("cargo:rerun-if-changed=../../app_light.ico");
        println!("cargo:rerun-if-changed=payload.tar.gz");
        embed_resource::compile("resources.rc", embed_resource::NONE);
    }
}
