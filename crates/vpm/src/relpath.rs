//! Lexical path arithmetic (no filesystem access): normalizing `.`/`..` and expressing one path
//! relative to another. Used for lockfile path sources and by the module loader.

use std::path::{Component, Path, PathBuf};

/// Lexically normalize `.` / `..` components. Leading `..` that cannot be popped are kept.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !matches!(
                    out.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_))
                ) {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Make `p` absolute against the current directory (lexically normalized).
pub fn absolute(p: &Path) -> PathBuf {
    if is_normal(p) {
        p.to_path_buf()
    } else if p.is_absolute() {
        normalize(p)
    } else {
        let cwd = std::env::current_dir().unwrap_or_default();
        normalize(&cwd.join(p))
    }
}

/// Is `p` absolute and what [`normalize`] makes of it, by its bytes: `/a/b`, with no empty, `.` or
/// `..` part? Taking a path apart and building it again is most of what [`absolute`] costs, and a
/// check of 2,000 modules asks for some 20,000 that are so. (On Windows, false: such a path has
/// prefixes and two separators.)
fn is_normal(p: &Path) -> bool {
    let bytes = p.as_os_str().as_encoded_bytes();
    let Some((b'/', parts)) = bytes.split_first().filter(|_| cfg!(unix)) else {
        return false;
    };
    (parts.split(|b| *b == b'/')).all(|part| !matches!(part, b"" | b"." | b".."))
}

/// `p` without the Windows verbatim prefix that `canonicalize` adds (`\\?\C:\x` -> `C:\x`,
/// `\\?\UNC\host\share` -> `\\host\share`), for tools that don't understand it (Node resolves
/// `\\?\D:\...` to the drive itself). Other paths are returned unchanged.
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

/// `path` relative to `base` as a `/`-separated string (both normalized, same anchor), e.g.
/// `relative("/a/b/c", "/a/x") == "../b/c"`. Returns `"."` for equal paths.
pub fn relative(path: &Path, base: &Path) -> String {
    let path: Vec<_> = normalize(path)
        .components()
        .map(|c| c.as_os_str().to_owned())
        .collect();
    let base: Vec<_> = normalize(base)
        .components()
        .map(|c| c.as_os_str().to_owned())
        .collect();
    let common = path.iter().zip(&base).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".to_string(); base.len() - common];
    parts.extend(
        path[common..]
            .iter()
            .map(|c| c.to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_taken_as_it_is_is_what_normalize_makes_of_it() {
        let parts = ["", ".", "..", "a", ".b", "..c", "d.", "é"];
        // Without a drive a path isn't absolute on Windows.
        let root = if cfg!(windows) { "C:" } else { "" };
        let mut taken = 0;
        for x in parts {
            for y in parts {
                for z in parts {
                    for p in [
                        format!("{root}/{x}/{y}/{z}"),
                        format!("{root}/{x}/{y}"),
                        format!("{root}/{x}"),
                    ] {
                        let p = Path::new(&p);
                        assert_eq!(absolute(p).as_os_str(), normalize(p).as_os_str(), "{p:?}");
                        taken += usize::from(is_normal(p));
                    }
                }
            }
        }
        assert_eq!(taken > 0, cfg!(unix));
    }

    #[test]
    fn plain_strips_the_verbatim_prefix() {
        assert_eq!(
            plain(Path::new(r"\\?\D:\a\b.mjs")),
            PathBuf::from(r"D:\a\b.mjs")
        );
        assert_eq!(
            plain(Path::new(r"\\?\UNC\host\share\x")),
            PathBuf::from(r"\\host\share\x")
        );
        assert_eq!(
            plain(Path::new(r"\\?\Volume{x}\y")),
            PathBuf::from(r"\\?\Volume{x}\y")
        );
        assert_eq!(plain(Path::new("/usr/lib/x")), PathBuf::from("/usr/lib/x"));
    }

    #[test]
    fn normalize_paths() {
        assert_eq!(normalize(Path::new("a/./b/../c")), Path::new("a").join("c"));
        assert_eq!(normalize(Path::new("../a")), Path::new("..").join("a"));
        assert_eq!(normalize(Path::new("/../a")), Path::new("/a"));
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative(Path::new("/a/b/c"), Path::new("/a/x")), "../b/c");
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/b")), ".");
        assert_eq!(relative(Path::new("/a/b/c/d"), Path::new("/a/b")), "c/d");
        assert_eq!(
            relative(Path::new("src/x.velt"), Path::new("")),
            "src/x.velt"
        );
    }
}
