//! The entries of phones in a package's record: the headers of Android's C library come with its NDK,
//! those of iOS with Xcode, so an author's machine may have neither. An entry made on another machine
//! is kept while the package is what it was then.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use velt_common::{ndk, target as triples};
use vpm::c_headers::{compile_digest, CHeaders, FILE};
use vpm::manifest::Manifest;

use crate::driver::{BuildError, Session};
use crate::native::{header_target, headers_machine, headers_missing};
use crate::style;

/// A phone's target, and one whose entry changes when the package's declarations do.
const PHONES: [(&str, &str); 4] = [
    ("aarch64-linux-android", "aarch64-unknown-linux-gnu"),
    ("x86_64-linux-android", "x86_64-unknown-linux-gnu"),
    ("aarch64-apple-ios", "aarch64-apple-darwin"),
    ("aarch64-apple-ios-sim", "aarch64-apple-darwin"),
];

/// Adds the phones' entries to `record`, which has the other targets', for the package at `root`. `Err`
/// for a check that fails for a phone in the package's `native.targets`; one that isn't there may not be
/// meant for it, and is left out with a warning.
pub(super) fn record(root: &Path, record: &mut CHeaders) -> Result<(), String> {
    let before = CHeaders::read(root).ok().flatten().unwrap_or_default();
    let manifest = Manifest::from_dir(root)?;
    let promised = |target: &str| manifest.c_targets.iter().any(|t| t == target);
    let mut missing: Vec<(&str, Vec<&str>)> = vec![];
    for (target, like) in PHONES {
        if headers_missing(target) {
            let with = read_with(root, &manifest, target)?;
            if !keep(root, &before, record, (target, like), with) {
                let machine = headers_machine(target);
                match missing.last_mut().filter(|(m, _)| *m == machine) {
                    Some((_, targets)) => targets.push(target),
                    None => missing.push((machine, vec![target])),
                }
            }
            continue;
        }
        let mut sess = Session::new();
        let Err(e) = super::super::check::check_package_for(&mut sess, target) else {
            super::add(record, sess, root, target);
            let name = header_target(target).unwrap_or(target);
            if record.checked.contains_key(name) || record.constants.contains_key(name) {
                let with = read_with(root, &manifest, target)?;
                record.phones.insert(name.to_string(), with);
            }
            continue;
        };
        if promised(target) {
            super::super::build::report(&sess, false);
            return Err(match e {
                BuildError::Failed(msg) => msg,
                _ => format!("the package's check for {target} failed; nothing was recorded"),
            });
        }
        let why = match e {
            BuildError::Failed(msg) => msg,
            _ => {
                let errors = sess.diagnostics.iter();
                let mut errors = errors.filter(|d| d.severity == velt_common::Severity::Error);
                errors
                    .next()
                    .map_or_else(String::new, |d| d.message.clone())
            }
        };
        style::warning(&format!("{FILE} has no entry for {target}: {why}"));
    }
    let nothing = record.checked.is_empty() && record.constants.is_empty();
    for (machine, targets) in missing.into_iter().filter(|_| !nothing) {
        let named = targets.join(" and ");
        let say = format!("{FILE} has no entry for {named}: run this on {machine} too");
        // The package says it is for that phone.
        match targets.iter().any(|t| promised(t)) {
            true => style::warning(&format!("{say}, as `native.targets` names it")),
            false => style::note(&format!("{say}, for those who build an app for it")),
        }
    }
    Ok(())
}

/// A digest of what the package at `root` has its declarations for `target` read with, besides the
/// text of the headers it read: the oldest system, each C library's headers, defines and includes there
/// (its `platforms` too), every header of the package, as a new one may be found before one that was read,
/// and the modules that declare C, of which `target` alone may load some.
fn read_with(root: &Path, manifest: &Manifest, target: &str) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut add = |text: &str| {
        h.update((text.len() as u64).to_le_bytes());
        h.update(text);
    };
    add(&ndk::clang_target(target));
    add(&triples::clang_triple(target, &triples::ios_oldest()));
    for (name, library) in manifest.c_libraries.iter().flatten() {
        let library = library.for_target(target);
        add(name);
        add(if library.unchecked { "unchecked" } else { "" });
        add(&compile_digest(&library.defines, &library.includes));
        add(&library.headers.len().to_string());
        library.headers.iter().for_each(|header| add(header));
    }
    for header in headers_below(root)? {
        let name = header.strip_prefix(root).unwrap_or(&header);
        add(&name.to_string_lossy().replace('\\', "/"));
        add(&crate::native::header_digest(&header).unwrap_or_default());
    }
    for file in vpm::contents::list_files(root)? {
        let path = root.join(&file);
        if !vpm::sources::is_source_file(&path) {
            continue;
        }
        let text = std::fs::read_to_string(&path);
        let text = text.map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        if text.contains("declare c") {
            add(&file);
            add(&text.replace("\r\n", "\n"));
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The files at and below `dir` that C includes, by their names, in order; not those of build folders.
fn headers_below(dir: &Path) -> Result<Vec<PathBuf>, String> {
    const ENDS: [&str; 6] = ["h", "hh", "hpp", "hxx", "inc", "def"];
    let unread = |e| format!("cannot read `{}`: {e}", dir.display());
    let mut found = vec![];
    for entry in std::fs::read_dir(dir).map_err(unread)? {
        let path = entry.map_err(unread)?.path();
        if path.is_dir() {
            if vpm::sources::walks_into(&path) {
                found.extend(headers_below(&path)?);
            }
        } else if path
            .extension()
            .is_some_and(|e| ENDS.iter().any(|end| e.eq_ignore_ascii_case(end)))
        {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// Keeps the entry for `target` that the package's record had `before`, made where its headers are: when
/// what it is read `with` is what it was, the entry for `like`, and every header that it read.
fn keep(
    root: &Path,
    before: &CHeaders,
    now: &mut CHeaders,
    (target, like): (&str, &str),
    with: String,
) -> bool {
    let (Some(name), Some(like)) = (header_target(target), header_target(like)) else {
        return false;
    };
    let (checked, constants) = (before.checked.get(name), before.constants.get(name));
    let of_like = |r: &CHeaders| (r.checked.get(like).cloned(), r.constants.get(like).cloned());
    let libraries = checked.into_iter().flat_map(|l| l.values());
    let mut headers = (libraries.map(|l| &l.headers))
        .chain(constants.map(|c| &c.headers))
        .flatten();
    let same = (checked.is_some() || constants.is_some())
        && before.phones.get(name) == Some(&with)
        && of_like(before) == of_like(now)
        && headers.all(|(file, digest)| {
            crate::native::header_digest(&root.join(file)).as_ref() == Some(digest)
        });
    if same {
        let name = name.to_string();
        now.checked
            .extend(checked.map(|l| (name.clone(), l.clone())));
        now.constants
            .extend(constants.map(|c| (name.clone(), c.clone())));
        now.phones.insert(name, with);
    }
    same
}
