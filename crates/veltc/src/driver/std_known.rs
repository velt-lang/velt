//! What std's functions throw, kept for every check (velt_sema `std_known`, #2501): where the
//! table is, when it is this std's, and making it.
//!
//! - A toolchain carries one beside its snapshot of std (`<prefix>/lib/std-snapshot/std.known`,
//!   written by `velt cache std-snapshot`), under the compiler's version. The build cache holds
//!   one per std root, written by `velt cache warm`, under the compiler's identity.
//! - It names each module it was made from with the hash of its file's contents. A check takes it
//!   only when every std module of its load is one of those with the contents it has now, which
//!   std's snapshot knows without reading the file; std modules the check demands later are
//!   compared as they come ([`super::StdLoad::serve`]).
//! - A check with much of std compares the files of the hooks and prelude modules it hasn't loaded
//!   as well, and does without the bodies of the functions that run those too ([`MANY`]).
//! - No table, or one that is damaged, of another compiler or of another std: the check looks at
//!   every body, and says nothing of it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use velt_loader::LoadState;
use velt_sema::std_known::{take_made, StdKnown};
use velt_sema::SourceModule;

use super::{BuildError, CheckScope, Session};

/// The build cache's kind for the tables.
const KIND: &str = "std-known";
/// The table's file in a toolchain's `lib/std-snapshot`.
const SHIPPED: &str = "std.known";

/// `VELT_STD_KNOWN=off`: checks look at every std body they reach.
fn off() -> bool {
    std::env::var("VELT_STD_KNOWN").is_ok_and(|v| crate::build_cache::is_off(&v))
}

/// The table for a check of `modules`, when there is one of their std. Off with the build cache,
/// as std's snapshot is.
pub(super) fn open(
    sess: &Session,
    scope: &CheckScope,
    (state, modules): (&LoadState, &[SourceModule]),
) -> Option<StdKnown> {
    if !scope.check_only || scope.eager_std || scope.units || sess.make_std_known || off() {
        return None;
    }
    let cache = crate::build_cache::cache()?;
    let std = velt_loader::std_root()?;
    let std_modules = || modules.iter().filter(|m| m.is_std);
    let tables = [(cached(&std), true), (shipped(&std), false)];
    for (table, own) in tables {
        let Some((path, key)) = table else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(table) = StdKnown::open(bytes, &key.0) else {
            trace(|| format!("{}: damaged, or another compiler's", path.display()));
            continue;
        };
        match std_modules().find(|m| !is_same(&table, state, &sess.sm, m)) {
            Some(m) => trace(|| format!("{}: made from another {}", path.display(), m.path)),
            None => {
                if own {
                    cache.used_own(&path);
                }
                let modules: Vec<&str> = std_modules().map(|m| m.path.as_str()).collect();
                let beyond = modules.len() >= MANY && beyond_is_same(&table, state, &modules);
                if beyond {
                    trace(|| "with what is beyond the loaded modules".into());
                }
                trace(|| format!("{}: used", path.display()));
                return Some(match beyond {
                    true => table.knowing_beyond(),
                    false => table,
                });
            }
        }
    }
    None
}

/// How many std modules a program loads for its check to compare the files of those beyond them too
/// (`StdKnown::beyond`, about 200 files). For the prelude alone, also about 200 modules, that would
/// take as long as the bodies the check then does without; a program with a server or a TLS client
/// has about 700, and its check does a fifth less.
const MANY: usize = 300;

/// Are the std modules that the functions of std `modules` run code of, but don't import (hooks of
/// the language, prelude modules loaded on use), the ones `table` was made from? By the contents of
/// their files, which aren't parsed.
pub(super) fn beyond_is_same(table: &StdKnown, state: &LoadState, modules: &[&str]) -> bool {
    let beyond = table.beyond(modules.iter().copied());
    let (Some(beyond), Some(std)) = (beyond, velt_loader::std_root()) else {
        return false;
    };
    let loaded: HashSet<&str> = modules.iter().copied().collect();
    let other = (beyond.into_iter())
        .filter(|m| !loaded.contains(m))
        .find(|m| hash_of(state, &std, m).as_ref() != table.module_hash(m));
    if let Some(m) = other {
        trace(|| format!("not beyond what is loaded: made from another {m}"));
    }
    other.is_none()
}

/// The hash of the contents of std module `path`'s file, which the check may not have loaded.
fn hash_of(state: &LoadState, std: &Path, path: &str) -> Option<[u8; 32]> {
    let rel = path.strip_prefix("std/")?;
    let files = [format!("{rel}.velt"), format!("{rel}/index.velt")];
    let hash = |file: &String| state.std_file_hash_unread(&std.join(file));
    bytes_of(&files.iter().find_map(hash)?)
}

/// `VELT_STD_KNOWN_TRACE`: which table a check took, and why not another.
pub(super) fn trace(said: impl Fn() -> String) {
    if std::env::var_os("VELT_STD_KNOWN_TRACE").is_some() {
        eprintln!("velt-std-known: {}", said());
    }
}

/// Is std module `m` of a load the one `table` was made from?
pub(super) fn is_same(
    table: &StdKnown,
    state: &LoadState,
    sm: &velt_common::SourceMap,
    m: &SourceModule,
) -> bool {
    let Some(known) = table.module_hash(&m.path) else {
        return false;
    };
    let file = sm.get(m.file);
    let hash = (state.std_file_hash(&file.path))
        .unwrap_or_else(|| vpm::probe::content_hash(file.text().as_bytes()));
    bytes_of(&hash).as_ref() == Some(known)
}

/// Is the file of std module `path`, which the load doesn't have, the one `table` was made from?
/// A module no file has the plain name of (a target's variant) is not known to be.
pub(super) fn is_same_file(table: &StdKnown, state: &LoadState, path: &str) -> bool {
    let (Some(known), Some(std)) = (table.module_hash(path), velt_loader::std_root()) else {
        return false;
    };
    let Some(rel) = path.strip_prefix("std/") else {
        return false;
    };
    let files = [format!("{rel}.velt"), format!("{rel}/index.velt")];
    let hash = (files.iter()).find_map(|f| state.std_file_hash_unread(&std.join(f)));
    hash.and_then(|h| bytes_of(&h)).as_ref() == Some(known)
}

/// The bytes a hash of [`vpm::probe::content_hash`] spells in hexadecimal.
fn bytes_of(hash: &str) -> Option<[u8; 32]> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let b = hash.as_bytes();
    let mut out = [0; 32];
    if b.len() != 64 {
        return None;
    }
    for (o, [high, low]) in out.iter_mut().zip(b.as_chunks::<2>().0) {
        *o = digit(*high)? << 4 | digit(*low)?;
    }
    Some(out)
}

/// The build cache's table for the std at `std`, and the key it is written under.
fn cached(std: &Path) -> Option<(PathBuf, velt_build_cache::Key)> {
    let real = std::fs::canonicalize(std).ok()?;
    let name = velt_build_cache::Key::of(&[real.as_os_str().as_encoded_bytes()]);
    let dir = crate::build_cache::cache()?.own_dir(KIND);
    let key = crate::build_cache::compiler_identity();
    Some((dir.join(name.hex()), key))
}

/// The table of the toolchain whose std is at `std`, and the key it is written under.
fn shipped(std: &Path) -> Option<(PathBuf, velt_build_cache::Key)> {
    let real = std::fs::canonicalize(std).ok()?;
    let path = real.parent()?.join("lib/std-snapshot").join(SHIPPED);
    Some((path, crate::build_cache::version_identity()))
}

/// The table of the std this `velt` finds, from a check of all of it, under `key`.
fn made(key: &velt_build_cache::Key) -> Result<Vec<u8>, String> {
    let mut sess = Session::new();
    sess.make_std_known = true;
    let (opts, scope) = crate::commands::check::whole_std().map_err(|e| said(&sess, e))?;
    super::check_with(&mut sess, &opts, &scope).map_err(|e| said(&sess, e))?;
    let made = take_made().ok_or("the check of std kept nothing")?;
    let hash = |file| {
        let text = sess.sm.get(file).text();
        bytes_of(&vpm::probe::content_hash(text.as_bytes()))
    };
    Ok(made.encode(&key.0, hash))
}

/// Why std's check failed, in a line.
fn said(sess: &Session, e: BuildError) -> String {
    let first = sess.diagnostics.first().map(|d| d.message.clone());
    format!("std does not check: {}", first.unwrap_or(format!("{e:?}")))
}

/// `velt cache std-snapshot`: write the table of this `velt`'s std into `out`, a toolchain's
/// `lib/std-snapshot`. Returns the file and its size.
pub(crate) fn ship(out: &Path) -> Result<(PathBuf, usize), String> {
    let bytes = made(&crate::build_cache::version_identity())?;
    let path = out.join(SHIPPED);
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(out).map_err(failed)?;
    std::fs::write(&path, &bytes).map_err(failed)?;
    Ok((path, bytes.len()))
}

/// `velt cache warm`: make the build cache's table for this `velt`'s std unless it, or the
/// toolchain's, is of that std as it is now. Whether it was made.
pub(crate) fn warm() -> Result<bool, String> {
    let std = velt_loader::std_root().ok_or("no std root")?;
    let Some((path, key)) = cached(&std).filter(|_| !off()) else {
        return Ok(false);
    };
    let files = super::all_std::std_files(&std).map_err(|e| format!("{e:?}"))?;
    let kept = std::iter::once((path.clone(), key)).chain(shipped(&std));
    for (path, key) in kept {
        let table = std::fs::read(path).ok();
        if table.is_some_and(|b| StdKnown::open(b, &key.0).is_some_and(|t| is_of(&t, &std, &files)))
        {
            return Ok(false);
        }
    }
    let bytes = made(&key)?;
    let dir = (crate::build_cache::cache().ok_or("no build cache")?).own_dir_for_write(KIND);
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    // Moved into place whole: a check that reads it meanwhile sees the old one or this one.
    let tmp = (dir.map_err(failed)?).join(format!(".tmp-{}", std::process::id()));
    let moved = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &path));
    if moved.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    moved.map_err(failed).map(|()| true)
}

/// Was `table` made from the std `files` (below `std`) as they are now? A file it doesn't have
/// is a variant of another target's.
fn is_of(table: &StdKnown, std: &Path, files: &[PathBuf]) -> bool {
    let mut had = 0;
    for file in files {
        let rel = file.strip_prefix(std).unwrap_or(file).to_string_lossy();
        let path = format!("std/{}", velt_loader::module_path(&rel.replace('\\', "/")));
        let Some(known) = table.module_hash(&path) else {
            continue;
        };
        let now = std::fs::read(file).ok();
        if now
            .and_then(|b| bytes_of(&vpm::probe::content_hash(&b)))
            .as_ref()
            != Some(known)
        {
            return false;
        }
        had += 1;
    }
    had == table.len().0
}

#[cfg(test)]
#[path = "std_known_tests.rs"]
mod tests;
