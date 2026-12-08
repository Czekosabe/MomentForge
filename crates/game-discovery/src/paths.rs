//! Path comparison for rules and install directories: case-insensitive, `/` = `\`, `\\?\` prefix and trailing separators ignored, and
//! "is under" respects directory boundaries (`c:\games\foo` does not contain `c:\games\foobar\x.exe`).

/// Canonical form used for every stored and compared path. Not a file-system call: no symlink or 8.3 resolution (documented limit).
pub fn normalize(path: &str) -> String {
    let mut s: String = path.trim().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\") {
        // `\\?\UNC\server\share` keeps its UNC meaning, `\\?\C:\x` becomes `C:\x`
        s = match rest
            .strip_prefix("UNC\\")
            .or_else(|| rest.strip_prefix("unc\\"))
        {
            Some(unc) => format!("\\\\{unc}"),
            None => rest.to_string(),
        };
    }
    let unc = s.starts_with("\\\\");
    let mut out = String::with_capacity(s.len());
    let mut last_sep = false;
    for ch in s.chars() {
        if ch == '\\' {
            if last_sep {
                continue;
            }
            last_sep = true;
        } else {
            last_sep = false;
        }
        out.push(ch);
    }
    if unc {
        out.insert(0, '\\');
    }
    while out.len() > 3 && out.ends_with('\\') {
        out.pop();
    }
    out.to_lowercase()
}

/// `path` equals `dir` or lies below it (both normalised by the caller).
pub fn is_under(path: &str, dir: &str) -> bool {
    if dir.is_empty() {
        return false;
    }
    if path == dir {
        return true;
    }
    let d = dir.trim_end_matches('\\');
    path.len() > d.len() && path.starts_with(d) && path.as_bytes()[d.len()] == b'\\'
}

/// Does the normalised `path` contain the directory-name sequence `needle` (e.g. `\steamapps\common\`) on component boundaries?
pub fn contains_component_seq(path: &str, needle: &str) -> bool {
    let hay = format!("{path}\\");
    hay.contains(needle)
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

pub fn parent(path: &str) -> Option<&str> {
    path.rfind('\\')
        .map(|i| &path[..i])
        .filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_separators_prefix() {
        assert_eq!(normalize("C:/Games//Foo\\"), "c:\\games\\foo");
        assert_eq!(normalize("\\\\?\\C:\\Games\\Foo.exe"), "c:\\games\\foo.exe");
        assert_eq!(
            normalize("\\\\?\\UNC\\Srv\\Share\\a.exe"),
            "\\\\srv\\share\\a.exe"
        );
        assert_eq!(normalize("C:\\"), "c:\\");
    }

    #[test]
    fn under_respects_boundaries() {
        assert!(is_under("c:\\games\\foo\\a.exe", "c:\\games\\foo"));
        assert!(is_under("c:\\games\\foo", "c:\\games\\foo"));
        assert!(!is_under("c:\\games\\foobar\\a.exe", "c:\\games\\foo"));
        assert!(!is_under("c:\\games\\foo", ""));
    }

    #[test]
    fn component_sequences() {
        assert!(contains_component_seq(
            "d:\\steamlibrary\\steamapps\\common\\x\\x.exe",
            "\\steamapps\\common\\"
        ));
        assert!(!contains_component_seq(
            "d:\\mysteamapps\\common\\x.exe",
            "\\steamapps\\common\\"
        ));
    }

    #[test]
    fn name_and_parent() {
        assert_eq!(file_name("c:\\a\\b.exe"), "b.exe");
        assert_eq!(parent("c:\\a\\b.exe"), Some("c:\\a"));
        assert_eq!(parent("b.exe"), None);
    }
}
