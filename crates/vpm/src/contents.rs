//! The contents of a package as distributed: `package.velt`, everything under `src/`, the record
//! of its C declarations' header check (`c-headers.json`, [`crate::c_headers`]), its license files
//! ([`is_license_file`]), and for a
//! package with C libraries it builds (from `sources` or a Rust `crate`) those, without `.git/`
//! and build output: a `target/` directly under `native/` or beside a `Cargo.toml` (a crate's
//! `src/target/` is a module, and is shipped), and any `target/` under `src/`.
//! `packages/vpm/src/files/` lists and hashes the same files when it publishes and fetches.

use std::path::Path;

use sha2::{Digest, Sha256};

use crate::manifest::{Manifest, C_SOURCES_DIR, MANIFEST_FILE, SRC_DIR};

/// The checksums of a package's prebuilt libraries, which `velt publish` puts into it
/// (`packages/registry-core/src/native/native_libraries.velt`).
const NATIVE_LIBRARIES_FILE: &str = "native-libraries.json";

/// Package files relative to `root`, `/`-separated, sorted (deterministic hashing).
pub fn list_files(root: &Path) -> Result<Vec<String>, String> {
    let manifest = root.join(MANIFEST_FILE);
    if !manifest.is_file() {
        return Err(format!("`{}` has no {MANIFEST_FILE}", root.display()));
    }
    let mut files = vec![MANIFEST_FILE.to_string()];
    if root.join(crate::c_headers::FILE).is_file() {
        files.push(crate::c_headers::FILE.to_string());
    }
    files.extend(license_files(root)?);
    // An unreadable manifest has no C sources here; it is reported where it is parsed.
    let native = std::fs::read_to_string(&manifest)
        .ok()
        .and_then(|text| Manifest::parse_installed(&text).ok())
        .is_some_and(|m| m.has_c_sources());
    if native && root.join(NATIVE_LIBRARIES_FILE).is_file() {
        files.push(NATIVE_LIBRARIES_FILE.to_string());
    }
    for dir in [Some(SRC_DIR), native.then_some(C_SOURCES_DIR)] {
        let Some(dir) = dir.filter(|d| root.join(d).is_dir()) else {
            continue;
        };
        collect(&root.join(dir), dir, dir == C_SOURCES_DIR, &mut files)?;
    }
    files.sort();
    Ok(files)
}

/// Whether `name`, at a package's root, is a license file, which is distributed with it: it begins
/// with `LICENSE`, `LICENCE`, `COPYING` or `NOTICE`, in any case (`isLicenseFile` in
/// `packages/registry-core/src/archive.velt`).
fn is_license_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["license", "licence", "copying", "notice"]
        .iter()
        .any(|n| name.starts_with(n))
}

/// The license files at `root`: files, not links, as what a link leads to may be outside the package.
fn license_files(root: &Path) -> Result<Vec<String>, String> {
    let unread = |e| format!("cannot read `{}`: {e}", root.display());
    let mut files = vec![];
    for entry in std::fs::read_dir(root).map_err(unread)? {
        let entry = entry.map_err(unread)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // Its own type: `file_type` follows no link.
        if is_license_file(&name) && entry.file_type().map_err(unread)?.is_file() {
            files.push(name);
        }
    }
    Ok(files)
}

/// Whether directory `name` in `dir` (`rel` in the package; `native`: under `native/`) is not
/// distributed: `.git`, and `target` where it is build output.
fn skipped(dir: &Path, rel: &str, name: &str, native: bool) -> bool {
    match name {
        ".git" => true,
        "target" => !native || rel == C_SOURCES_DIR || dir.join("Cargo.toml").is_file(),
        _ => false,
    }
}

fn collect(dir: &Path, rel: &str, native: bool, out: &mut Vec<String>) -> Result<(), String> {
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read `{}`: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let child = format!("{rel}/{name}");
        if path.is_dir() {
            if skipped(dir, rel, &name, native) {
                continue;
            }
            collect(&path, &child, native, out)?;
        } else {
            out.push(child);
        }
    }
    Ok(())
}

/// [`checksum_of`] the package's files.
pub fn checksum(root: &Path) -> Result<String, String> {
    checksum_of(root, &list_files(root)?)
}

/// `sha256:<hex>` over `files` (relative to `root`, sorted): for each, its relative path, a NUL,
/// its length and its bytes. Line endings are hashed as stored.
pub(crate) fn checksum_of(root: &Path, files: &[String]) -> Result<String, String> {
    let mut hasher = Sha256::new();
    for rel in files {
        let path = root.join(rel);
        let bytes =
            std::fs::read(&path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    let hash = hasher.finalize();
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("sha256:{hex}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn lists_and_hashes_what_is_distributed() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path();
        write(a, "package.velt", "");
        write(a, "src/lib.velt", "export function f() {}");
        write(a, "src/sub/x.velt", "");
        write(a, "c-headers.json", "{}");
        assert_eq!(
            list_files(a).unwrap(),
            [
                "c-headers.json",
                "package.velt",
                "src/lib.velt",
                "src/sub/x.velt"
            ]
        );
        let sum = checksum(a).unwrap();
        assert!(sum.starts_with("sha256:") && sum.len() == 7 + 64);
        write(a, "target/junk", "ignored");
        assert_eq!(checksum(a).unwrap(), sum);
        write(a, "src/lib.velt", "export function g() {}");
        assert_ne!(checksum(a).unwrap(), sum);
    }

    #[test]
    fn license_files_at_the_root_are_included() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path();
        write(a, "package.velt", "");
        write(a, "src/lib.velt", "");
        let bare = checksum(a).unwrap();
        write(a, "README.md", "");
        write(a, "docs/LICENSE", "");
        write(a, "COPYING.d/x", "");
        write(a, "UNLICENSE", "");
        assert_eq!(checksum(a).unwrap(), bare);
        let names = [
            "COPYING",
            "LICENSE-MIT",
            "Licence.txt",
            "NOTICE",
            "license.md",
        ];
        for name in names {
            write(a, name, "text");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("README.md", a.join("LICENSE-LINK")).unwrap();
        let mut expected = names.map(String::from).to_vec();
        expected.extend(["package.velt".into(), "src/lib.velt".into()]);
        assert_eq!(list_files(a).unwrap(), expected);
        // What packages/vpm's test of the same files says.
        assert_eq!(
            checksum(a).unwrap(),
            "sha256:b12a8b5c2f1c72f12ef9f11b12251403cb21dd98202b8914ca4b9b16fcea12fb"
        );
    }

    #[test]
    fn native_sources_are_included() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path();
        write(
            a,
            "package.velt",
            "export const pkg: Package = { name: \"a\", version: \"1.0.0\", native: { c: { x: { sources: [\"native/x.c\"], unchecked: true } } } };",
        );
        write(a, "src/lib.velt", "");
        write(a, "native/x.c", "");
        write(a, "native/sub/x.h", "");
        write(a, "native/target/x86_64-unknown-linux-gnu/native.json", "");
        write(a, "rs/Cargo.toml", "");
        assert_eq!(
            list_files(a).unwrap(),
            [
                "native/sub/x.h",
                "native/x.c",
                "package.velt",
                "src/lib.velt"
            ]
        );
    }

    /// A crate's `target/` beside its `Cargo.toml` is build output; its `src/target/` module is
    /// a source, shipped and hashed.
    #[test]
    fn a_crate_s_target_module_is_shipped_and_its_build_output_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path();
        write(
            a,
            "package.velt",
            "export const pkg: Package = { name: \"a\", version: \"1.0.0\", native: { c: { md: { crate: \"native/md\", unchecked: true } } } };",
        );
        write(a, "src/lib.velt", "");
        write(a, "src/target/x.velt", "");
        write(a, "native/md/Cargo.toml", "");
        write(a, "native/md/Cargo.lock", "");
        write(a, "native/md/src/lib.rs", "");
        write(a, "native/md/src/target/mod.rs", "");
        write(a, "native/md/target/release/libmd.a", "");
        write(a, "native/target/x86_64-unknown-linux-gnu/native.json", "");
        assert_eq!(
            list_files(a).unwrap(),
            [
                "native/md/Cargo.lock",
                "native/md/Cargo.toml",
                "native/md/src/lib.rs",
                "native/md/src/target/mod.rs",
                "package.velt",
                "src/lib.velt"
            ]
        );
    }

    #[test]
    fn missing_manifest_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(list_files(tmp.path()).unwrap_err().contains("package.velt"));
    }
}
