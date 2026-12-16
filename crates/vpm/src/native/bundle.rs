//! Native bundles as files: listing, the content checksum `velt.lock.json` pins, and what a
//! bundle's metadata may say. `packages/vpm/src/native/` packs, exchanges and unpacks them.

use std::path::Path;

use crate::native::{c_library_files, NativeMeta, LEGACY_META_FILE, META_FILE, NATIVE_ABI};

/// The bundle's files relative to `dir`, sorted.
pub fn list_files(dir: &Path) -> Result<Vec<String>, String> {
    if !dir.join(META_FILE).is_file() {
        let old = dir.join(LEGACY_META_FILE);
        if old.is_file() {
            return Err(crate::json_file::legacy_error(
                &old,
                META_FILE,
                "rebuild the bundle with `velt native build`",
            ));
        }
        return Err(format!(
            "`{}` is not a native bundle (no {META_FILE})",
            dir.display()
        ));
    }
    let mut files = vec![META_FILE.to_string()];
    for sub in ["shared", "static"] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in entries.flatten() {
            if e.path().is_file() {
                files.push(format!("{sub}/{}", e.file_name().to_string_lossy()));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// `sha256:<hex>` of the bundle at `dir` (the hash of [`crate::contents::checksum`]).
pub fn checksum(dir: &Path) -> Result<String, String> {
    crate::contents::checksum_of(dir, &list_files(dir)?)
}

/// A bundle's metadata must describe what it is used as, and name only its own (checksummed)
/// `files`: each C library under the names of [`c_library_files`], for its package and target
/// only, and every file there, so what the linker and the loader use is what the checksum covers,
/// and a DLL copied beside an executable can't replace another package's. A bundle without C
/// libraries is a Rust crate's (the old native ABI), which velt no longer loads.
pub fn check_meta(
    meta: &NativeMeta,
    (name, version, target): (&str, &str, &str),
    files: &[String],
    what: &str,
) -> Result<(), String> {
    if meta.package != name || meta.version != version || meta.target != target {
        return Err(format!(
            "{what} is the native library of `{} {}` for {}, not of `{name} {version}` for {target}",
            meta.package, meta.version, meta.target
        ));
    }
    if meta.c.is_empty() || meta.abi > NATIVE_ABI || !meta.exports.is_empty() {
        return Err(format!(
            "{what} is a Rust crate's native library (the old native ABI), which velt no longer supports: its package must declare its C functions with `declare c` instead"
        ));
    }
    for (lib, actual) in &meta.c {
        let name_ok = !lib.is_empty()
            && lib
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !name_ok {
            return Err(format!(
                "{what}: `{lib}` in {META_FILE} is not a C library name"
            ));
        }
        let expected = c_library_files(&meta.package, lib, &meta.target);
        if *actual != expected {
            return Err(format!(
                "{what}: C library `{lib}` in {META_FILE} must have the files {expected:?}, not {actual:?}"
            ));
        }
        let all = [
            Some(&actual.shared),
            actual.import_lib.as_ref(),
            actual.static_lib.as_ref(),
        ];
        if let Some(missing) = all.into_iter().flatten().find(|f| !files.contains(f)) {
            return Err(format!(
                "{what}: C library `{lib}` has no `{missing}` in the bundle"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A Rust crate's bundle, as velt wrote them for the old native ABI, is refused.
    #[test]
    fn a_rust_crates_bundle_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let b = tmp.path().join("b");
        std::fs::create_dir_all(b.join("shared")).unwrap();
        std::fs::create_dir_all(b.join("static")).unwrap();
        std::fs::write(b.join("shared/libvelt_native_p.so"), b"ELF").unwrap();
        std::fs::write(b.join("static/p.o"), b"ELF").unwrap();
        let meta = r#"{
  "package": "p",
  "version": "1.0.0",
  "target": "x86_64-unknown-linux-gnu",
  "abi": 3,
  "shared": "shared/libvelt_native_p.so",
  "static": "static/p.o",
  "exports": {
    "velt_p__open": "()->u64"
  }
}
"#;
        std::fs::write(b.join(META_FILE), meta).unwrap();
        let open = crate::native::NativeLib::open(&b, crate::native::NativeOrigin::Prebuilt);
        let e = open.map(drop).unwrap_err();
        assert!(e.contains("a Rust crate's native library"), "{e}");
    }

    #[test]
    fn a_bundle_with_the_former_native_toml_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let b = tmp.path().join("b");
        c_bundle(&b, "x86_64-unknown-linux-gnu");
        std::fs::rename(b.join(META_FILE), b.join(LEGACY_META_FILE)).unwrap();
        let e = list_files(&b).unwrap_err();
        assert!(e.contains("(the file is now `native.json`)"), "{e}");
        assert!(e.contains("velt native build"), "{e}");
    }

    /// A bundle of C libraries for `target`, as `c_build` writes it.
    fn c_bundle(dir: &Path, target: &str) -> NativeMeta {
        let files = c_library_files("p", "tiny", target);
        let meta = NativeMeta {
            package: "p".into(),
            version: "1.0.0".into(),
            target: target.into(),
            abi: 0,
            exports: BTreeMap::new(),
            c: BTreeMap::from([("tiny".to_string(), files.clone())]),
        };
        std::fs::create_dir_all(dir.join("shared")).unwrap();
        std::fs::create_dir_all(dir.join("static")).unwrap();
        std::fs::write(dir.join(META_FILE), meta.to_json()).unwrap();
        let all = [
            Some(&files.shared),
            files.import_lib.as_ref(),
            files.static_lib.as_ref(),
        ];
        for file in all.into_iter().flatten() {
            std::fs::write(dir.join(file), b"library").unwrap();
        }
        meta
    }

    #[test]
    fn a_bundle_of_c_libraries_is_read_and_hashed() {
        let tmp = tempfile::tempdir().unwrap();
        for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
            let b = tmp.path().join(target);
            let meta = c_bundle(&b, target);
            let lib =
                crate::native::NativeLib::open(&b, crate::native::NativeOrigin::Prebuilt).unwrap();
            assert_eq!(lib.meta, meta);
            assert_eq!(NativeMeta::read(&b).unwrap(), meta);
            let sum = checksum(&b).unwrap();
            std::fs::write(b.join("stray.txt"), "not part of the bundle").unwrap();
            assert_eq!(checksum(&b).unwrap(), sum);
            std::fs::write(b.join(&meta.c["tiny"].shared), "another").unwrap();
            assert_ne!(checksum(&b).unwrap(), sum);
        }
    }

    /// `native.json` is not trusted for a C library's files: the linker and the loader take what
    /// it names, and a DLL goes beside the executable.
    #[test]
    fn a_c_library_names_only_its_own_files() {
        let tmp = tempfile::tempdir().unwrap();
        let target = "x86_64-pc-windows-msvc";
        let id = ("p", "1.0.0", target);
        let open = |meta: &NativeMeta, dir: &Path| {
            std::fs::write(dir.join(META_FILE), meta.to_json()).unwrap();
            check_meta(meta, id, &list_files(dir).unwrap(), "test")
        };
        let b = tmp.path().join("b");
        let good = c_bundle(&b, target);

        let mut escaping = good.clone();
        escaping.c.get_mut("tiny").unwrap().shared = "../../evil.dll".into();
        assert!(open(&escaping, &b)
            .unwrap_err()
            .contains("must have the files"));

        let mut others = good.clone();
        others.c.get_mut("tiny").unwrap().shared = "shared/other.dll".into();
        assert!(open(&others, &b)
            .unwrap_err()
            .contains("must have the files"));

        let mut renamed = good.clone();
        let files = renamed.c.remove("tiny").unwrap();
        renamed.c.insert("../tiny".into(), files);
        assert!(open(&renamed, &b)
            .unwrap_err()
            .contains("is not a C library name"));

        let mut empty = good.clone();
        empty.c.clear();
        assert!(open(&empty, &b).unwrap_err().contains("a Rust crate's"));

        let mut exporting = good.clone();
        exporting
            .exports
            .insert("velt_p__x".into(), "()->u64".into());
        assert!(open(&exporting, &b).unwrap_err().contains("a Rust crate's"));

        let mut abi = good.clone();
        abi.abi = 3;
        assert!(open(&abi, &b).unwrap_err().contains("a Rust crate's"));

        std::fs::write(b.join(META_FILE), good.to_json()).unwrap();
        std::fs::remove_file(b.join(good.c["tiny"].import_lib.as_ref().unwrap())).unwrap();
        assert!(open(&good, &b).unwrap_err().contains("has no `shared/"));
    }
}
