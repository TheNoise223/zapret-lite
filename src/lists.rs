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
    ("smarthosts-exclude-user.txt", "Исключения для SmartHosts", true),
    ("youtube-bad-nodes.txt", "Замедленные ноды YouTube (127.0.0.2)", true),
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
        return Err(if crate::i18n::is_en() {
            format!("Invalid list name: {name}")
        } else {
            format!("Недопустимое имя списка: {name}")
        });
    };
    if require_writable && !*editable {
        return Err(if crate::i18n::is_en() {
            format!("List {fname} is read-only")
        } else {
            format!("Список {fname} доступен только для чтения")
        });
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

/// Normalizes a domain pattern to lowercase without leading `.` or `^`.
pub fn normalize_domain(raw: &str) -> Option<String> {
    let clean = raw
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('^')
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

/// Allocation-free check: returns true if normalized `domain` equals `excluded` or is a subdomain of it.
#[inline]
pub fn is_same_or_subdomain(domain: &str, excluded: &str) -> bool {
    if domain == excluded {
        return true;
    }
    let Some(prefix) = domain.strip_suffix(excluded) else {
        return false;
    };
    prefix.ends_with('.')
}

/// Returns true if `domain` equals `excluded` or is a subdomain of `excluded`.
/// Example: `encore.scdn.co` matches `scdn.co`, while `notscdn.co` does not.
pub fn domain_matches_excluded(domain: &str, excluded: &str) -> bool {
    let Some(a) = normalize_domain(domain) else {
        return false;
    };
    let Some(b) = normalize_domain(excluded) else {
        return false;
    };
    is_same_or_subdomain(&a, &b)
}

/// Reads normalized domain entries from any list file under `bin/lists/`.
pub fn read_domain_entries(root: &Path, filename: &str) -> Vec<String> {
    let path = lists_dir(root).join(filename);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .filter_map(normalize_domain)
        .collect()
}

/// Removes entries from `bin/lists/list-auto.txt` that match any domain (or its subdomain)
/// in `excluded_domains`. Preserves blank lines and `#`-comments; writes atomically.
pub fn prune_auto_hostlist(root: &Path, excluded_domains: &[String]) -> Result<(usize, usize), String> {
    let path = lists_dir(root).join("list-auto.txt");
    if !path.exists() {
        return Ok((0, 0));
    }
    let normalized_excl: Vec<String> = excluded_domains
        .iter()
        .filter_map(|d| normalize_domain(d))
        .collect();
    let content = fs::read_to_string(&path).map_err(|e| format!("read list-auto.txt: {e}"))?;
    if normalized_excl.is_empty() {
        return Ok((0, count_entries(&content)));
    }

    let mut kept_lines: Vec<String> = Vec::new();
    let mut removed = 0usize;
    for line in content.replace("\r\n", "\n").lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            kept_lines.push(line.to_string());
            continue;
        }
        let is_excluded = normalize_domain(trimmed)
            .map(|dom| normalized_excl.iter().any(|ex| is_same_or_subdomain(&dom, ex)))
            .unwrap_or(false);
        if is_excluded {
            removed += 1;
        } else {
            kept_lines.push(line.to_string());
        }
    }

    let final_text = if kept_lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", kept_lines.join("\n"))
    };
    let remaining = count_entries(&final_text);

    if removed > 0 {
        let tmp = path.with_extension("txt.tmp");
        fs::write(&tmp, final_text.as_bytes())
            .map_err(|e| format!("write temp list-auto.txt: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| format!("replace list-auto.txt: {e}"))?;
    }
    Ok((removed, remaining))
}

/// Removes all domain entries from `bin/lists/list-auto.txt`, keeping `#`-comments intact.
pub fn clear_auto_hostlist(root: &Path) -> Result<(usize, usize), String> {
    let path = lists_dir(root).join("list-auto.txt");
    if !path.exists() {
        return Ok((0, 0));
    }
    let content = fs::read_to_string(&path).map_err(|e| format!("read list-auto.txt: {e}"))?;
    let mut kept_lines: Vec<String> = Vec::new();
    let mut removed = 0usize;
    for line in content.replace("\r\n", "\n").lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            kept_lines.push(line.to_string());
        } else {
            removed += 1;
        }
    }
    let final_text = if kept_lines.is_empty() {
        "# zapret-lite: автоматически обнаруженные домены\n".to_string()
    } else {
        format!("{}\n", kept_lines.join("\n"))
    };
    if removed > 0 {
        let tmp = path.with_extension("txt.tmp");
        fs::write(&tmp, final_text.as_bytes())
            .map_err(|e| format!("write temp list-auto.txt: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| format!("replace list-auto.txt: {e}"))?;
    }
    Ok((removed, 0))
}

fn count_entries_file(path: &Path) -> usize {
    use std::io::{BufRead, BufReader};
    let Ok(file) = fs::File::open(path) else {
        return 0;
    };
    BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .count()
}

pub fn list_all(root: &Path) -> Vec<ListMeta> {
    LISTS
        .iter()
        .map(|(name, label, editable)| {
            let path = lists_dir(root).join(name);
            let meta = fs::metadata(&path).ok();
            ListMeta {
                name: (*name).to_string(),
                label: (*label).to_string(),
                editable: *editable,
                entries: count_entries_file(&path),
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

const DEFAULT_USER_LISTS: &[(&str, &str)] = &[
    ("list-general-user.txt", "domain.example.abc\n"),
    ("list-exclude-user.txt", "domain.example.abc\n"),
    ("ipset-exclude-user.txt", "203.0.113.113/32\n"),
    (
        "smarthosts-exclude-user.txt",
        "# Исключения доменов для SmartHosts (по одному на строку)\n",
    ),
    (
        "list-auto.txt",
        "# zapret-lite: автоматически обнаруженные домены\n# Строки можно добавлять и удалять вручную.\n",
    ),
];

/// Creates missing user list files expected by `winws.exe`/`winws2.exe` without overwriting existing ones.
pub fn ensure_user_lists(root: &Path) -> Result<Vec<&'static str>, String> {
    let dir = lists_dir(root);
    fs::create_dir_all(&dir).map_err(|e| format!("create lists dir: {e}"))?;
    let mut created = Vec::new();
    for &(name, default_content) in DEFAULT_USER_LISTS {
        let path = dir.join(name);
        if !path.exists() {
            fs::write(&path, default_content.as_bytes())
                .map_err(|e| format!("create {name}: {e}"))?;
            created.push(name);
        }
    }
    Ok(created)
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

    #[test]
    fn prune_auto_hostlist_removes_exact_and_subdomains_preserving_comments() {
        let root = std::env::temp_dir().join(format!(
            "zapret_lite_prune_auto_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let initial = "\
# zapret-lite auto list
scdn.co
encore.scdn.co
.Sub.Spotify.COM
notscdn.co
clientconfig.akamai.steamstatic.com

youtube.com
";
        write_list(&root, "list-auto.txt", initial).unwrap();
        let excluded = vec![
            "scdn.co".to_string(),
            ".spotify.com".to_string(),
            "^steamstatic.com".to_string(),
        ];
        let (removed, remaining) = prune_auto_hostlist(&root, &excluded).unwrap();
        assert_eq!(removed, 4);
        assert_eq!(remaining, 2);

        let after = read_list(&root, "list-auto.txt").unwrap();
        assert!(after.contains("# zapret-lite auto list"));
        assert!(after.contains("notscdn.co"));
        assert!(after.contains("youtube.com"));
        assert!(!after.contains("encore.scdn.co"));
        assert!(!after.contains("Spotify.COM"));
        assert!(!after.contains("steamstatic.com"));

        let (cleared, rem_after_clear) = clear_auto_hostlist(&root).unwrap();
        assert_eq!(cleared, 2);
        assert_eq!(rem_after_clear, 0);
        let after_clear = read_list(&root, "list-auto.txt").unwrap();
        assert!(after_clear.contains("# zapret-lite auto list"));
        assert!(!after_clear.contains("youtube.com"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn is_same_or_subdomain_handles_edge_cases() {
        assert!(is_same_or_subdomain("spotify.com", "spotify.com"));
        assert!(is_same_or_subdomain("api.spotify.com", "spotify.com"));
        assert!(is_same_or_subdomain("a.b.spotify.com", "spotify.com"));
        assert!(!is_same_or_subdomain("notspotify.com", "spotify.com"));
        assert!(!is_same_or_subdomain("spotify.com.evil", "spotify.com"));
        assert!(domain_matches_excluded(".API.Spotify.COM.", "spotify.com"));
    }

    #[test]
    fn ensure_user_lists_creates_missing_without_overwriting_existing() {
        let root = std::env::temp_dir().join(format!(
            "zapret_lite_ensure_lists_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);

        write_list(&root, "ipset-exclude-user.txt", "198.51.100.7/32").unwrap();
        let created = ensure_user_lists(&root).unwrap();
        assert_eq!(created.len(), 4);
        assert!(!created.contains(&"ipset-exclude-user.txt"));
        assert!(created.contains(&"list-general-user.txt"));
        assert!(created.contains(&"list-exclude-user.txt"));
        assert!(created.contains(&"smarthosts-exclude-user.txt"));
        assert!(created.contains(&"list-auto.txt"));

        assert_eq!(
            read_list(&root, "ipset-exclude-user.txt").unwrap(),
            "198.51.100.7/32\n"
        );
        let _ = fs::remove_dir_all(&root);

        let fresh = ensure_user_lists(&root).unwrap();
        assert_eq!(fresh.len(), 5);
        assert_eq!(
            read_list(&root, "ipset-exclude-user.txt").unwrap(),
            "203.0.113.113/32\n"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
