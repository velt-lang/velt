//! What in a root directory is the cache's, told by what it holds and not by its name alone: a
//! `$VELT_BUILD_CACHE` may name any directory, and a user's `v1` and `v2` are not old layouts. Every
//! removal asks here first ([`is_ours`]), and in doubt a file stays.

use std::fs;
use std::path::Path;

use crate::hosts::{HOSTS, HOST_LOCK};
use crate::{files, is_layout, limit, LAYOUT, MARKER, STAMP};

/// What file managers put into any directory they show: it says nothing about whose it is.
const HARMLESS: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// Everything directly in `dir`, by name, and whether it is a directory (a link is none);
/// `None` when it can't all be read.
fn entries(dir: &Path) -> Option<Vec<(String, bool)>> {
    let read = fs::read_dir(dir).ok()?;
    read.map(|e| {
        let e = e.ok()?;
        let name = e.file_name().into_string().ok()?;
        Some((name, e.file_type().ok()?.is_dir()))
    })
    .collect()
}

/// Is everything in `dir` that isn't [`HARMLESS`] so?
fn all(dir: &Path, so: impl Fn(&str, bool) -> bool) -> bool {
    entries(dir).is_some_and(|all| {
        all.iter()
            .all(|(name, is_dir)| HARMLESS.contains(&name.as_str()) || so(name, *is_dir))
    })
}

fn is_hex(name: &str, len: usize) -> bool {
    name.len() == len && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Is `path` with this name in a root what the cache makes there?
pub(crate) fn is_ours(path: &Path, name: &str) -> bool {
    match name {
        MARKER => true,
        "warm" => all(path, |n, is_dir| match is_dir {
            true => n == "hooks" && all(&path.join(n), |n, is_dir| !is_dir && is_warm_file(n)),
            false => is_warm_file(n),
        }),
        HOSTS => all(path, |n, is_dir| is_dir && is_host(&path.join(n), n)),
        _ => is_layout(name) && is_layout_dir(path),
    }
}

/// Is `dir`, called `name` among the hosts, one?
pub(crate) fn is_host(dir: &Path, name: &str) -> bool {
    is_hex(name, 32) && dir.join(HOST_LOCK).is_file()
}

/// A marker or a lock of a warm-up: named by a hash.
fn is_warm_file(name: &str) -> bool {
    is_hex(name.split('.').next().unwrap_or_default(), 64)
}

/// A layout's directory has the stamp of its collections or its count, and beside them only the
/// directories of kinds, which hold packs and the directories of the larger entries.
fn is_layout_dir(dir: &Path) -> bool {
    let stamped = fs::read(dir.join("gc-stamp")).is_ok_and(|s| s.is_empty() || s == STAMP);
    // A lookup before the first store leaves this layout's directory with locks alone.
    let is_new = || {
        dir.ends_with(LAYOUT)
            && (files::files_under(dir).iter()).all(|f| f.extension().is_some_and(|e| e == "lock"))
    };
    (stamped || limit::is_count(dir) || is_new())
        && all(dir, |name, is_dir| match is_dir {
            true => all(&dir.join(name), |n, is_dir| match is_dir {
                true => ["large", "files", "own"].contains(&n),
                false => [".idx", ".pack", ".lock", ".tmp"]
                    .iter()
                    .any(|e| n.ends_with(e)),
            }),
            false => name == "gc-stamp" || limit::is_own_file(name),
        })
}

/// May the unmarked directory `root` be taken for a cache: is there nothing in it but what the
/// cache makes?
pub(crate) fn is_only_ours(root: &Path) -> bool {
    !root.exists() || all(root, |name, _| is_ours(&root.join(name), name))
}
