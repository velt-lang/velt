//! The names in `<root>/warm/`, where warm-ups leave their markers and the prebuilt hook modules their
//! manifests. Who writes there takes the path from here, and [`is_ours`] knows each: a name made
//! elsewhere would make the directory a stranger's (`form`), and a cleared cache would never be
//! collected again.

use std::path::{Path, PathBuf};

use crate::form::{all, is_hex};
use crate::Key;

/// The directory in the root.
pub(crate) const WARM: &str = "warm";
const HOOKS: &str = "hooks";
const SWEPT: &str = "swept";
const OBJECTS: &str = "-objects";
const ALL: &str = "-all";
const OUT: &str = "out-";
const HELD: &str = "held";
const PACKAGE: &str = "-package";
const PACKAGES_LOCK: &str = "packages.lock";
const AT_WORK: &str = "at-work.lock";

/// What a warm-up filled the cache with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warmed {
    /// Compiled functions, without clang.
    Code,
    /// Objects optimized by LLVM that debug builds link.
    Objects,
    /// Those of every warm-up program, and what release and WebAssembly builds link.
    All,
}

/// The marker that `toolchain` warmed the cache with `what`; its lock has the extension `lock`.
pub fn warm_marker(root: &Path, toolchain: &Key, what: Warmed) -> PathBuf {
    let kind = match what {
        Warmed::Code => "",
        Warmed::Objects => OBJECTS,
        Warmed::All => ALL,
    };
    root.join(WARM).join(format!("{}{kind}", toolchain.hex()))
}

/// The marker that what programs use of a package was compiled, or failed to be; `key` is of the package's
/// contents and of who compiled it.
pub fn package_marker(root: &Path, key: &Key) -> PathBuf {
    root.join(WARM).join(format!("{}{PACKAGE}", key.hex()))
}

/// What the one who compiles packages into the cache holds, once its directory is there.
pub fn packages_lock(root: &Path) -> std::io::Result<std::fs::File> {
    let dir = root.join(WARM);
    std::fs::create_dir_all(&dir)?;
    std::fs::File::create(dir.join(PACKAGES_LOCK))
}

/// Held by each command somebody waits for while it compiles, so that who compiles packages in the background steps
/// aside ([`is_at_work`]). It waits for nothing and fails at nothing: without the directory, which a warm-up
/// makes, or on a file system without locks there is none.
pub fn at_work(root: &Path) -> Option<std::fs::File> {
    let file = at_work_file(root)?;
    // Who asks holds it for a moment.
    (0..100).find_map(|_| match file.try_lock_shared() {
        Ok(()) => Some(true),
        Err(std::fs::TryLockError::WouldBlock) => {
            std::thread::yield_now();
            None
        }
        Err(std::fs::TryLockError::Error(_)) => Some(false),
    })?;
    Some(file)
}

/// Does a command compile that somebody waits for ([`at_work`])?
pub fn is_at_work(root: &Path) -> bool {
    let held = |f: std::fs::File| matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock));
    at_work_file(root).is_some_and(held)
}

fn at_work_file(root: &Path) -> Option<std::fs::File> {
    // Windows locks no file that is open for appending alone.
    let mut how = std::fs::File::options();
    how.create(true).write(true).truncate(false);
    how.open(root.join(WARM).join(AT_WORK)).ok()
}

/// Where this process's warm-up puts the programs it compiles.
pub fn warm_out(root: &Path) -> PathBuf {
    root.join(WARM).join(format!("{OUT}{}", std::process::id()))
}

/// [`warm_out`] made, and held until the file given back is dropped. What warm-ups that were killed
/// left is removed: a directory nobody holds.
pub fn hold_warm_out(root: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    /// A directory another warm-up has made and not taken yet is younger.
    const UNTAKEN: std::time::Duration = std::time::Duration::from_secs(60);
    let out = warm_out(root);
    for e in std::fs::read_dir(root.join(WARM))
        .into_iter()
        .flatten()
        .flatten()
    {
        let dir = e.path();
        if dir == out || !e.file_name().to_string_lossy().starts_with(OUT) {
            continue;
        }
        // Its lock is kept while it is removed, so its owner, if it is only just taking it, sees that.
        let held = std::fs::File::open(dir.join(HELD));
        let left = match &held {
            Ok(held) => held.try_lock().is_ok(),
            Err(_) => {
                let made = e.metadata().and_then(|m| m.modified()).ok();
                made.and_then(|t| t.elapsed().ok())
                    .is_some_and(|a| a > UNTAKEN)
            }
        };
        if left {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    // Between the file and its lock another warm-up may take it for one left behind.
    loop {
        std::fs::create_dir_all(&out)?;
        let held = match std::fs::File::create(out.join(HELD)) {
            Ok(held) => held,
            Err(_) if !out.exists() => continue,
            Err(e) => return Err(e),
        };
        held.lock()?;
        if out.join(HELD).exists() {
            return Ok((out, held));
        }
    }
}

/// The directory of the prebuilt hook modules' manifests.
pub fn hooks_dir(root: &Path) -> PathBuf {
    root.join(WARM).join(HOOKS)
}

/// In [`hooks_dir`]: the manifest of the module with this key; its lock has the extension `lock`.
pub fn hook_manifest(hooks: &Path, key: &Key) -> PathBuf {
    hooks.join(key.hex())
}

/// In [`hooks_dir`]: when stale pins were removed last.
pub fn hooks_swept(hooks: &Path) -> PathBuf {
    hooks.join(SWEPT)
}

/// Does `dir`, the root's [`WARM`], hold only what the functions above name?
pub(crate) fn is_ours(dir: &Path) -> bool {
    // A lock, or a file being written, has an extension.
    let hash = |name: &str| {
        let name = name.split('.').next().unwrap_or_default();
        let kind = [OBJECTS, ALL, PACKAGE]
            .iter()
            .find_map(|k| name.strip_suffix(k));
        is_hex(kind.unwrap_or(name), 64)
    };
    let hook = |name: &str, is_dir: bool| !is_dir && (name == SWEPT || hash(name));
    all(dir, |name, is_dir| match is_dir {
        false => [PACKAGES_LOCK, AT_WORK].contains(&name) || hash(name),
        true => {
            let pid = name.strip_prefix(OUT);
            (name == HOOKS && all(&dir.join(name), hook))
                || pid.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any number of commands compile at once, and who asks sees that one does, until the last ended.
    #[test]
    fn who_compiles_is_seen_until_he_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert!(at_work(root).is_none(), "no warm-up made the directory");
        assert!(!is_at_work(root));
        std::fs::create_dir(root.join(WARM)).unwrap();
        assert!(!is_at_work(root));
        let (one, two) = (at_work(root), at_work(root));
        assert!(one.is_some() && two.is_some() && is_at_work(root));
        drop(one);
        assert!(is_at_work(root));
        drop(two);
        assert!(!is_at_work(root));
        assert!(is_ours(&root.join(WARM)));
    }

    /// What a killed warm-up left goes at the next one; what a running one holds stays.
    #[test]
    fn what_killed_warm_ups_left_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = |pid: &str| root.join(WARM).join(format!("{OUT}{pid}"));
        for pid in ["1", "2"] {
            std::fs::create_dir_all(dir(pid)).unwrap();
            std::fs::write(dir(pid).join(HELD), "").unwrap();
            std::fs::write(dir(pid).join("warm"), "a program").unwrap();
        }
        // Made just now, not taken yet.
        std::fs::create_dir_all(dir("3")).unwrap();
        let running = std::fs::File::open(dir("2").join(HELD)).unwrap();
        running.lock().unwrap();
        let (out, held) = hold_warm_out(root).unwrap();
        assert!(!dir("1").exists());
        assert!(dir("2").is_dir() && dir("3").is_dir() && out.is_dir());
        drop((running, held));
        hold_warm_out(root).unwrap();
        assert!(!dir("2").exists());
    }
}
