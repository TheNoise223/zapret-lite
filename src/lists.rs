use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListMeta {
    pub name: String,
    pub label: String,
    pub editable: bool,
    pub entries: usize,
    pub size_bytes: u64,
}

const LISTS: &[(&str, &str, bool)] = &[
    ("list-general-user.txt", "Свои домены (включить в обход)", true),
    ("list-exclude-user.txt", "Свои исключения (мимо обхода)", true),
    ("ipset-exclude-user.txt", "Свои IP-исключения", true),
    ("list-auto.txt", "Авто-список (--hostlist-auto)", true),
    ("list-general.txt", "Базовый список доменов", false),
    ("list-google.txt", "Google / YouTube", false),
    ("list-exclude.txt", "Базовые исключения", false),
    ("ipset-exclude.txt", "Базовые IP-исключения", false),
];

fn lists_dir(root: &Path) -> PathBuf {
    root.join("bin").join("lists")
}

fn resolve_allowed(root: &Path, name: &str, require_writable: bool) -> Result<PathBuf, String> {
    let Some((fname, _, editable)) = LISTS.iter().find(|(n, _, _)| *n == name) else {
        return Err(format!("Недопустимое имя списка: {name}"));
    };
    if require_writable && !*editable {
        return Err(format!("Список {fname} доступен только для чтения"));
    }
    Ok(lists_dir(root).join(fname))
}

fn count_entries(content: &str) -> usize {
    content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .count()
}

pub fn list_all(root: &Path) -> Vec<ListMeta> {
    LISTS
        .iter()
        .map(|(name, label, editable)| {
            let path = lists_dir(root).join(name);
            let meta = fs::metadata(&path).ok();
            let content = fs::read_to_string(&path).unwrap_or_default();
            ListMeta {
                name: (*name).to_string(),
                label: (*label).to_string(),
                editable: *editable,
                entries: count_entries(&content),
                size_bytes: meta.map(|m| m.len()).unwrap_or(0),
            }
        })
        .collect()
}

pub fn read_list(root: &Path, name: &str) -> Result<String, String> {
    let path = resolve_allowed(root, name, false)?;
    if !path.exists() {
        return Ok(String::new());
    }
    fs::read_to_string(&path).map_err(|e| format!("read {name}: {e}"))
}

pub fn write_list(root: &Path, name: &str, content: &str) -> Result<usize, String> {
    let path = resolve_allowed(root, name, true)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create lists dir: {e}"))?;
    }
    let normalized = content.replace("\r\n", "\n");
    let final_text = if normalized.is_empty() || normalized.ends_with('\n') {
        normalized
    } else {
        format!("{normalized}\n")
    };
    let tmp = path.with_extension("txt.tmp");
    fs::write(&tmp, final_text.as_bytes()).map_err(|e| format!("write temp {name}: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("replace {name}: {e}"))?;
    Ok(count_entries(&final_text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_and_readonly() {
        let root = std::env::temp_dir().join(format!("zapret_lite_lists_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        assert!(read_list(&root, "../configs/settings.json").is_err());
        assert!(write_list(&root, "list-general.txt", "example.com").is_err());
        let n = write_list(&root, "list-exclude-user.txt", "# comment\nfoo.com\nbar.com").unwrap();
        assert_eq!(n, 2);
        assert_eq!(
            read_list(&root, "list-exclude-user.txt").unwrap(),
            "# comment\nfoo.com\nbar.com\n"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
