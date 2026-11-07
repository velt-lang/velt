//! The package cache: registry packages extracted to `<cache>/<name>-<version>/`, the directory the
//! compiler reads them from. For the local registry "extracting" is a copy. A new copy is verified
//! against the content checksum, and a cached one against its stamp as far as the command asks
//! ([`crate::tree_stamp`]), so a tampered cache or registry entry is caught where the same rules
//! catch one in a git or url tree. Native bundles are cached
//! per target under `<cache>/native/<name>-<version>/<triple>/` ([`fetch_native`]) and verified the
//! same way **before** they are placed where the compiler loads or links them.

use std::path::{Path, PathBuf};

use semver::Version;

use crate::contents;
use crate::locations::Locations;
use crate::native::bundle;
use crate::tree_stamp::{self, TreeCheck, TreeHash};

/// Ensure `name` `version` is in the cache with contents hashing to `checksum`; returns its dir.
/// A cached copy is looked at as far as `check` says ([`crate::tree_stamp`]); one found changed is
/// replaced from the registry, and a registry copy with the wrong checksum is an error. A new copy
/// is verified beside the cache entry and then renamed into place, so a killed install never
/// leaves part of a package there, and concurrent installs each place a whole one.
pub fn fetch(
    loc: &Locations,
    (name, version): (&str, &Version),
    checksum: &str,
    check: TreeCheck,
) -> Result<PathBuf, String> {
    let dir = loc.cached_package(name, version);
    if is_cached(loc, &dir, checksum, check) {
        return Ok(dir);
    }
    let published = loc.registry_package(name, version);
    if loc.remote.is_none() && !published.is_dir() {
        return Err(format!(
            "`{name}` {version} is missing from the registry `{}`",
            loc.registry.display()
        ));
    }
    let staged = crate::extract::staging(&dir)?;
    let named = |e: String| format!("`{name}` {version}: {e}");
    let filled = match &loc.remote {
        Some(url) => crate::remote::download(url, name, version, checksum, &staged)
            .map(drop)
            .map_err(named),
        None => contents::copy_package(&published, &staged)
            .map_err(named)
            .and_then(|()| {
                let actual = contents::checksum(&staged)?;
                match actual == checksum {
                    true => Ok(()),
                    false => Err(format!(
                        "checksum mismatch for `{name}` {version}: expected {checksum}, registry contents hash to {actual}"
                    )),
                }
            }),
    };
    let placed = filled.and_then(|()| place(&staged, &dir, checksum));
    if placed.is_err() {
        let _ = std::fs::remove_dir_all(&staged);
    }
    placed.map(|()| dir)
}

/// Whether `dir` is a cache entry with `checksum`, as far as `check` looks. A link in its place
/// is not what an install put there: the stamp would describe wherever it leads.
fn is_cached(loc: &Locations, dir: &Path, checksum: &str, check: TreeCheck) -> bool {
    let is_dir = dir.symlink_metadata().is_ok_and(|m| m.is_dir());
    // Only the answer matters: any difference from the lock replaces the entry.
    let mismatch = |_: &str, _: &str| String::new();
    let read = || TreeHash::Contents.read(dir);
    is_dir && tree_stamp::checksum(loc, dir, (Some(checksum), check), mismatch, read).is_ok()
}

/// How many times [`place`] tries while concurrent installs move the same entry.
const PLACE_TRIES: usize = 64;

/// Rename the verified tree `staged` to `dir`. When a concurrent install gets in the way, whatever
/// is then at `dir` serves if it is the same package; if not, this tree takes its place.
fn place(staged: &Path, dir: &Path, checksum: &str) -> Result<(), String> {
    let mut result = Ok(());
    for _ in 0..PLACE_TRIES {
        let exists = dir.symlink_metadata().is_ok();
        result = crate::extract::place(staged, dir, exists);
        if result.is_ok() {
            return result;
        }
        if contents::checksum(dir).is_ok_and(|sum| sum == checksum) {
            let _ = std::fs::remove_dir_all(staged);
            return Ok(());
        }
        std::thread::yield_now();
    }
    result
}

/// Ensure the `target` native bundle of `name` `version` is in the cache with contents hashing to
/// `checksum` (from `velt.lock.json` / the index); returns its directory. A download or registry
/// copy is verified in a staging directory and only then moved into place.
pub fn fetch_native(
    loc: &Locations,
    name: &str,
    version: &Version,
    target: &str,
    checksum: &str,
) -> Result<PathBuf, String> {
    let dir = loc.cached_native(name, version, target);
    if dir.is_dir() && bundle::checksum(&dir).is_ok_and(|sum| sum == checksum) {
        return Ok(dir);
    }
    let staging = dir.with_extension("partial");
    if let Some(url) = &loc.remote {
        crate::remote::download_native(url, name, version, target, checksum, &staging)?;
    } else {
        let published = loc.registry_native(name, version, target);
        if !published.is_dir() {
            return Err(format!(
                "the {target} native library of `{name}` {version} is missing from the registry `{}`",
                loc.registry.display()
            ));
        }
        bundle::copy(&published, &staging)?;
        let actual = bundle::checksum(&staging)?;
        if actual != checksum {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!(
                "checksum mismatch for the {target} native library of `{name}` {version}: expected {checksum}, the registry's hashes to {actual}"
            ));
        }
    }
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("cannot clean `{}`: {e}", dir.display()))?;
    }
    std::fs::rename(&staging, &dir)
        .map_err(|e| format!("cannot write `{}`: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetches_verifies_and_repairs() {
        let tmp = tempfile::tempdir().unwrap();
        let loc = Locations::under(tmp.path());
        let pkg = tmp.path().join("p");
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::write(
            pkg.join(crate::manifest::MANIFEST_FILE),
            "export const pkg: Package = { name: \"p\", version: \"1.0.0\" };",
        )
        .unwrap();
        std::fs::write(pkg.join("src/lib.velt"), "export const X: i64 = 1;\n").unwrap();
        let entry = crate::registry::publish(&pkg, &loc).unwrap();
        let v = Version::new(1, 0, 0);

        let dir = fetch(&loc, ("p", &v), &entry.checksum, TreeCheck::Files).unwrap();
        assert_eq!(dir, loc.cache.join("p-1.0.0"));
        assert!(dir.join("src/lib.velt").is_file());

        // A corrupted cache entry is replaced.
        std::fs::write(dir.join("src/lib.velt"), "tampered").unwrap();
        fetch(&loc, ("p", &v), &entry.checksum, TreeCheck::Files).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("src/lib.velt")).unwrap(),
            "export const X: i64 = 1;\n"
        );

        let err = fetch(&loc, ("p", &v), "sha256:bad", TreeCheck::Files).unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
        assert!(
            fetch(&loc, ("p", &Version::new(9, 0, 0)), "x", TreeCheck::Files)
                .unwrap_err()
                .contains("missing")
        );

        // A version published before `package.velt` cannot be installed, and the error says why.
        let old = loc.registry_package("p", &v);
        std::fs::rename(
            old.join(crate::manifest::MANIFEST_FILE),
            old.join("velt.toml"),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir); // the failed fetch above may have removed it
        let err = fetch(&loc, ("p", &v), &entry.checksum, TreeCheck::Files).unwrap_err();
        assert!(err.starts_with("`p` 1.0.0: "), "{err}");
        assert!(err.contains("must publish a new version"), "{err}");

        // Nor one published with the manifest's old name.
        std::fs::rename(
            old.join("velt.toml"),
            old.join(crate::manifest::OLD_MANIFEST_FILE),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let err = fetch(&loc, ("p", &v), &entry.checksum, TreeCheck::Files).unwrap_err();
        assert!(err.contains(crate::manifest::OLD_MANIFEST_FILE), "{err}");
        assert!(err.contains("must publish a new version"), "{err}");
    }
}
