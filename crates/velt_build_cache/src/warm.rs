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
const OUT: &str = "out-";

/// The marker that `toolchain` warmed the cache, release objects too or not; its lock has the
/// extension `lock`.
pub fn warm_marker(root: &Path, toolchain: &Key, objects: bool) -> PathBuf {
    let kind = if objects { OBJECTS } else { "" };
    root.join(WARM).join(format!("{}{kind}", toolchain.hex()))
}

/// Where this process's warm-up puts the programs it compiles.
pub fn warm_out(root: &Path) -> PathBuf {
    root.join(WARM).join(format!("{OUT}{}", std::process::id()))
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
        is_hex(name.strip_suffix(OBJECTS).unwrap_or(name), 64)
    };
    let hook = |name: &str, is_dir: bool| !is_dir && (name == SWEPT || hash(name));
    all(dir, |name, is_dir| match is_dir {
        false => hash(name),
        true => {
            let pid = name.strip_prefix(OUT);
            (name == HOOKS && all(&dir.join(name), hook))
                || pid.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        }
    })
}
