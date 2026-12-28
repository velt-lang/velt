//! The machine's build cache (`velt_build_cache`) as the build uses it: where it is, how large it
//! may grow, and the backends' view of it.
//!
//! `$VELT_BUILD_CACHE`: the directory (default `$VELT_HOME/build-cache`; for a `velt` that cargo
//! built, `velt-build-cache` in its target directory), or `off` to build without it.
//! `$VELT_BUILD_CACHE_SIZE`: its size limit (`2G` by default; `500M`, `10G`, ...).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use velt_build_cache::Cache;

/// The cache this process uses, `None` when it is turned off or there is no home directory.
pub fn cache() -> Option<&'static Cache> {
    static CACHE: OnceLock<Option<Cache>> = OnceLock::new();
    CACHE.get_or_init(open).as_ref()
}

fn open() -> Option<Cache> {
    Some(with_limit(&root()?, limit()))
}

/// Set for what works on after the command that started it, and for all that starts.
pub(crate) const IN_BACKGROUND: &str = "VELT_IN_BACKGROUND";

/// Does this process work on after the command that started it ([`IN_BACKGROUND`])?
pub(crate) fn in_background() -> bool {
    std::env::var_os(IN_BACKGROUND).is_some()
}

/// Held while this process compiles what somebody waits for (`velt_build_cache::at_work`).
pub(crate) fn at_work() -> Option<std::fs::File> {
    velt_build_cache::at_work(&root().filter(|_| !in_background())?)
}

/// The cache at `root` ([`root`]), kept under `limit`.
pub fn with_limit(root: &Path, limit: u64) -> Cache {
    let cache = Cache::new(root, limit);
    let named = std::env::var_os("VELT_BUILD_CACHE").is_some_and(|v| !v.is_empty());
    match named {
        true => cache,
        false => cache.at_home(),
    }
}

/// Who compiles: this velt's version line and its executable's size and modification time (a
/// rebuilt development velt is another compiler). Every key of compiled code, the build stamp
/// and the warm-up marker include it.
pub fn compiler_identity() -> velt_build_cache::Key {
    let mut h = velt_build_cache::KeyHasher::new();
    h.part(crate::commands::version::version_line().as_bytes());
    let meta = std::env::current_exe()
        .ok()
        .and_then(|e| std::fs::metadata(e).ok());
    if let Some(meta) = meta {
        h.part(&meta.len().to_le_bytes());
        let time = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        h.part(&time.unwrap_or_default().as_nanos().to_le_bytes());
    }
    h.finish()
}

/// The compiler's version line alone, as a key: what a toolchain's shipped std snapshot is
/// written for (an install may change the executable's time, which [`compiler_identity`] holds).
pub fn version_identity() -> velt_build_cache::Key {
    let mut h = velt_build_cache::KeyHasher::new();
    h.part(b"velt version");
    h.part(crate::commands::version::version_line().as_bytes());
    h.finish()
}

/// The cache as the loader keeps std's parsed modules in it (`None` when it is turned off).
pub fn std_ast_cache() -> Option<velt_loader::StdAstCache<'static>> {
    static COMPILER: OnceLock<(velt_build_cache::Key, velt_build_cache::Key)> = OnceLock::new();
    let cache = cache()?;
    let (compiler, version) = *COMPILER.get_or_init(|| (compiler_identity(), version_identity()));
    Some(velt_loader::StdAstCache {
        cache,
        compiler,
        version,
    })
}

/// The cache's directory, `None` when it is turned off.
pub fn root() -> Option<PathBuf> {
    match std::env::var_os("VELT_BUILD_CACHE") {
        Some(v) if is_off(&v.to_string_lossy()) => None,
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => {
            let exe = std::env::current_exe().ok();
            match exe.as_deref().and_then(cargo_target_dir) {
                Some(target) => Some(target.join("velt-build-cache")),
                None => vpm::locations::velt_home()
                    .ok()
                    .map(|home| home.join("build-cache")),
            }
        }
    }
}

/// The cargo target directory `exe` was built into (`<target>/<profile>/velt`): the one holding
/// cargo's `.rustc_info.json`, or whose profile directory holds its `.cargo-lock` (cargo always
/// writes both; its `CACHEDIR.TAG` only into a directory it created itself). Builds of a source
/// checkout keep their cache beside their binaries, wherever `CARGO_TARGET_DIR` puts them, not
/// in the user's home.
fn cargo_target_dir(exe: &Path) -> Option<PathBuf> {
    let profile = exe.parent()?;
    let target = profile.parent()?;
    let cargo = target.join(".rustc_info.json").is_file() || profile.join(".cargo-lock").is_file();
    cargo.then(|| target.to_path_buf())
}

pub fn is_off(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "off" | "0" | "false" | "no" | "none"
    )
}

/// `$VELT_BUILD_CACHE_SIZE`, else the default.
pub fn limit() -> u64 {
    std::env::var("VELT_BUILD_CACHE_SIZE")
        .ok()
        .and_then(|v| velt_build_cache::parse_size(&v))
        .unwrap_or(velt_build_cache::DEFAULT_LIMIT)
}

/// Cranelift's compiled functions (`velt_codegen_cl::CodeCache`).
pub struct Functions(pub &'static Cache);

impl velt_codegen_cl::CodeCache for Functions {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get("cl", key)
    }

    fn put(&self, key: &[u8], value: &[u8]) {
        self.0.put("cl", key, value);
    }
}

/// Objects clang compiled from LLVM IR.
pub struct Objects(pub &'static Cache);

impl velt_codegen_cl::CodeCache for Objects {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get("llvm", key)
    }

    fn put(&self, key: &[u8], value: &[u8]) {
        self.0.put("llvm", key, value);
    }
}

/// What clang answered (`velt_codegen_llvm::set_probe_memo`), keyed by clang's path, size and time:
/// a release build no longer starts clang to find out which one it has, or whether it compiles for
/// this machine. The cache is opened only when the backend first asks.
pub struct ClangProbes;

impl velt_codegen_cl::CodeCache for ClangProbes {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        cache()?.get("clang-probe", key)
    }

    fn put(&self, key: &[u8], value: &[u8]) {
        if let Some(cache) = cache() {
            cache.put("clang-probe", key, value);
        }
    }
}

/// A batch of the cache's writes ([`Cache::batch`]) for a build or check: at its end they are
/// written, and the cache is kept under its limit.
pub fn batch() -> Option<KeptUnderLimit> {
    cache().map(|cache| KeptUnderLimit(cache, Some(cache.batch())))
}

/// The guard of [`batch`].
pub struct KeptUnderLimit(&'static Cache, Option<velt_build_cache::Batch<'static>>);

impl Drop for KeptUnderLimit {
    fn drop(&mut self) {
        self.1 = None;
        self.0.collect_garbage_if_due();
        if self.0.is_unkept() {
            crate::style::warning(
                "the directory $VELT_BUILD_CACHE names has other files than the build cache's, so \
                 velt removes nothing there and the cache can outgrow its limit; name an empty one",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_builds_keep_the_cache_in_their_target_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("debug/velt");
        assert_eq!(cargo_target_dir(&exe), None);
        // A target directory made before cargo ran has no `CACHEDIR.TAG`.
        std::fs::write(tmp.path().join(".rustc_info.json"), "{}").unwrap();
        assert_eq!(cargo_target_dir(&exe).as_deref(), Some(tmp.path()));
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(other.path().join("release")).unwrap();
        std::fs::write(other.path().join("release/.cargo-lock"), "").unwrap();
        let exe = other.path().join("release/velt");
        assert_eq!(cargo_target_dir(&exe).as_deref(), Some(other.path()));
    }

    #[test]
    fn off_values() {
        assert!(is_off("off") && is_off(" OFF ") && is_off("0") && is_off("false"));
        assert!(!is_off("/tmp/cache"));
    }
}
