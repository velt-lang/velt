//! `velt.lock.json`, as far as the compiler reads it: the version each package is locked to, which
//! the editor shows. `packages/vpm/src/lock/lockfile.velt` describes the file and writes it, and
//! the packages of a build come from the install record ([`crate::record`]).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

/// File name of the lockfile at the root package.
pub const LOCK_FILE: &str = "velt.lock.json";
/// The lockfile's former (TOML) name, no longer read.
pub const LEGACY_LOCK_FILE: &str = "velt.lock";

#[derive(Deserialize)]
struct Lockfile {
    #[serde(default)]
    packages: Vec<LockedPackage>,
}

#[derive(Deserialize)]
struct LockedPackage {
    name: String,
    version: String,
    #[serde(default)]
    source: String,
}

/// The versions the lockfile in `root` pins, by package name; none without a readable one (the
/// next install reports it).
pub fn locked_versions(root: &Path) -> BTreeMap<String, String> {
    let lock = std::fs::read_to_string(root.join(LOCK_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Lockfile>(&text).ok());
    lock.into_iter()
        .flat_map(|l| l.packages)
        .map(|p| (p.name, p.version))
        .collect()
}

/// Where the lockfile at `file` says each package comes from, by its name: `registry`,
/// `git+<url>?tag=<tag>&path=<path>#<commit>`; none without a readable one.
pub(crate) fn locked_sources(file: &Path) -> BTreeMap<String, String> {
    let lock = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Lockfile>(&text).ok());
    lock.into_iter()
        .flat_map(|l| l.packages)
        .map(|p| (p.name, p.source))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_versions_of_a_lockfile() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(locked_versions(tmp.path()).is_empty());
        let file = tmp.path().join(LOCK_FILE);
        std::fs::write(&file, "version = 1").unwrap();
        assert!(locked_versions(tmp.path()).is_empty());
        let text = r#"{ "version": 1, "velt": "0.2.0", "packages": [
            { "name": "json", "version": "1.2.0", "source": "registry", "checksum": "sha256:00" },
            { "name": "util", "version": "0.1.0", "source": "path+../util" }] }"#;
        std::fs::write(&file, text).unwrap();
        let versions = locked_versions(tmp.path());
        assert_eq!(versions.len(), 2);
        assert_eq!(versions["json"], "1.2.0");
    }
}
