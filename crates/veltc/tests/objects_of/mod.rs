//! Where `velt build -o` has the objects and stamps of a program (`OutputPaths::of`, #8632).

use std::path::{Path, PathBuf};

/// The directory of those of a program `<stem>[.exe]` built in `package`, which has built one of that name.
pub fn dir(package: &Path, stem: &str) -> PathBuf {
    let all = package.join("target/velt/objects");
    let of = |p: &PathBuf| {
        let name = p.file_name().unwrap().to_string_lossy();
        name.rsplit_once('-').is_some_and(|(of, _)| of == stem)
    };
    let dirs = std::fs::read_dir(&all).into_iter().flatten().flatten();
    let found: Vec<PathBuf> = dirs.map(|d| d.path()).filter(of).collect();
    assert_eq!(found.len(), 1, "`{stem}` in {}: {found:?}", all.display());
    found.into_iter().next().unwrap()
}
