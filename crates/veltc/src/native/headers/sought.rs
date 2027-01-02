//! Where clang would have found a header before the file it read: a header that newly stands there is read
//! instead, though every file that was read is as it was. So a check that is remembered, a build's stamp and
//! a version that `velt dev` keeps note these places too, each as a file that isn't there.
//!
//! clang says which files it read and not where it looked for them, so each name they were found by is asked
//! in every directory of the package's that the search goes through, and in those of the package's own headers,
//! whose `#include "x.h"` look beside them first. That is some places more than clang looked at (it stops where
//! it finds a file): a header that newly stands in one of those has the headers read once more.
//!
//! A header may ask for another without reading it (`#if __has_include("conf.h")`): the names the package's
//! own headers ask for so are looked for in the same places.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The digest noted of a file that isn't there.
pub(super) const ABSENT: &str = "";

/// The places among those of the package at `root` where a header that `files` were found as could newly
/// stand, for a clang run with the arguments `cc1`. zig's own directories don't change.
pub(super) fn places(root: &Path, cc1: &[String], files: &[PathBuf]) -> Vec<PathBuf> {
    let plain = |p: &Path| vpm::relpath::plain(p).to_path_buf();
    let root = plain(root);
    let searched: Vec<PathBuf> = searched(cc1).iter().map(|d| plain(d)).collect();
    let files: Vec<PathBuf> = files.iter().map(|f| plain(f)).collect();
    let own = |p: &PathBuf| p.starts_with(&root);
    let mut places = BTreeSet::new();
    let mut ask = |dirs: &mut dyn Iterator<Item = &Path>, names: &BTreeSet<&Path>| {
        for dir in dirs {
            let there = names.iter().map(|name| dir.join(name));
            places.extend(there.filter(|p| !p.exists()));
        }
    };
    let asked: Vec<PathBuf> = (files.iter().filter(|f| own(f)))
        .flat_map(|f| asked_for(&std::fs::read_to_string(f).unwrap_or_default()))
        .collect();
    let asked = || asked.iter().map(PathBuf::as_path);
    let names = files
        .iter()
        .flat_map(|f| searched.iter().filter_map(|dir| f.strip_prefix(dir).ok()))
        .chain(asked())
        .collect();
    let dirs = searched.iter().filter(|d| own(d)).map(PathBuf::as_path);
    ask(&mut dirs.into_iter(), &names);
    let beside: BTreeSet<&Path> = (files.iter().filter(|f| own(f)))
        .filter_map(|f| f.parent())
        .collect();
    let names = files
        .iter()
        .flat_map(|f| beside.iter().filter_map(|dir| f.strip_prefix(dir).ok()))
        .chain(asked())
        .collect();
    ask(&mut beside.iter().copied(), &names);
    places.into_iter().collect()
}

/// The names in the `__has_include("…")` and `__has_include(<…>)` of a header's `text`.
fn asked_for(text: &str) -> Vec<PathBuf> {
    let after = text.split("__has_include").skip(1);
    let names = after.filter_map(|rest| {
        let rest = rest.strip_prefix("_next").unwrap_or(rest).trim_start();
        let rest = rest.strip_prefix('(')?.trim_start();
        let (open, rest) = (rest.chars().next()?, rest.get(1..)?);
        let end = match open {
            '"' => '"',
            '<' => '>',
            _ => return None,
        };
        let name = rest.split(['\n', end]).next()?;
        rest[name.len()..].starts_with(end).then(|| name.into())
    });
    names.collect()
}

/// The directories `cc1` names for `#include`: `-I<dir>`, or an option with the directory after it.
fn searched(cc1: &[String]) -> Vec<PathBuf> {
    const AFTER: [&str; 6] = [
        "-I",
        "-iquote",
        "-isystem",
        "-idirafter",
        "-internal-isystem",
        "-internal-externc-isystem",
    ];
    let mut dirs = vec![];
    let mut args = cc1.iter();
    while let Some(arg) = args.next() {
        if AFTER.contains(&arg.as_str()) {
            dirs.extend(args.next().map(PathBuf::from));
        } else if let Some(dir) = arg.strip_prefix("-I") {
            dirs.push(dir.into());
        }
    }
    dirs
}

/// `files` that were read, and `places` that had none, with their digests; `None` where that is no longer so.
pub(super) fn noted(files: Vec<PathBuf>, places: Vec<PathBuf>) -> Option<Vec<(PathBuf, String)>> {
    let read = files.into_iter().map(|f| {
        let digest = super::file_digest(&f)?;
        Some((f, digest))
    });
    let absent = places
        .into_iter()
        .map(|p| (!p.exists()).then(|| (p, ABSENT.to_string())));
    read.chain(absent).collect()
}

/// Is `file` as it was `noted`?
pub(super) fn is_so(file: &Path, noted: &str) -> bool {
    super::file_digest(file).as_deref().unwrap_or(ABSENT) == noted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_asked_wherever_it_could_be_found_first() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = |name: &str| {
            let dir = tmp.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        let (root, native, more, zig) = (dir("p"), dir("p/native"), dir("p/more"), dir("zig"));
        let files = [
            native.join("a.h"),
            more.join("sub/b.h"),
            zig.join("stdio.h"),
        ];
        dir("p/more/sub");
        files.iter().for_each(|f| std::fs::write(f, "").unwrap());
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let cc1 = [
            format!("-I{}", text(&root)),
            "-I".into(),
            text(&more),
            "-internal-isystem".into(),
            text(&zig),
        ];
        let places = places(&root, &cc1, &files);
        let has = |p: &str| places.contains(&root.join(p));
        // By the search, by the including file's directory, and the C library's own.
        assert!(has("sub/b.h") && has("stdio.h") && has("more/stdio.h") && !has("more/a.h"));
        assert!(has("native/b.h") && has("more/sub/a.h"), "{places:?}");
        assert!(places.iter().all(|p| p.starts_with(&root) && !p.exists()));
        let noted = noted(files.to_vec(), places.clone()).unwrap();
        assert!(noted.iter().all(|(f, digest)| is_so(f, digest)));
        std::fs::write(root.join("stdio.h"), "").unwrap();
        assert!(!noted.iter().all(|(f, digest)| is_so(f, digest)));
    }

    #[test]
    fn a_header_that_is_only_asked_for_has_places_too() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("p");
        std::fs::create_dir_all(root.join("native")).unwrap();
        let header = root.join("native/a.h");
        let text = "#if __has_include(\"conf.h\") || __has_include( <sys/x.h> )\n#endif\n#ifdef __has_include\n#endif\n#if __has_include(NAME)\n#endif\n";
        std::fs::write(&header, text).unwrap();
        assert_eq!(asked_for(text), ["conf.h", "sys/x.h"].map(PathBuf::from));
        let cc1 = [format!("-I{}", root.display())];
        let places = places(&root, &cc1, &[header]);
        for place in ["native/conf.h", "conf.h", "sys/x.h"] {
            assert!(places.contains(&root.join(place)), "{place}: {places:?}");
        }
    }
}
