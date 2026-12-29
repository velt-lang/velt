//! Finished bundles kept for other checkouts of a package ([`Keeps`]): the same sources, built by the same
//! compiler, give the same files wherever they are. What a build may read that its key doesn't name makes
//! it one of its own ([`shared_key`]): it is compiled, as it always was.

use std::path::{Component, Path};

use sha2::{Digest, Sha256};

use super::{apple_sdk, native_files, CBuildRequest};
use crate::manifest::C_SOURCES_DIR;
use crate::native::META_FILE;

/// Where finished bundles are kept, each under a key of everything it is made of.
pub trait Keeps {
    /// The one kept under `key`, whole, or none.
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn put(&self, key: &str, bundle: &[u8]);
}

/// What a source may ask of files that the compiler's list of what it read says nothing of: whether one is
/// there, what the assembler takes in (its words in either case), and when the source itself was changed.
const UNLISTED: [&str; 5] = [
    "__has_include",
    "__has_embed",
    ".include",
    "incbin",
    "__TIMESTAMP__",
];

/// Variables that zig, or the clang in it, takes files or arguments from.
const VARIABLES: [&str; 12] = [
    "CCC_OVERRIDE_OPTIONS",
    "COMPILER_PATH",
    "CPLUS_INCLUDE_PATH",
    "GCC_EXEC_PREFIX",
    "IPHONEOS_DEPLOYMENT_TARGET",
    "LIBRARY_PATH",
    "MACOSX_DEPLOYMENT_TARGET",
    "NIX_CFLAGS_COMPILE",
    "NIX_CFLAGS_LINK",
    "NIX_LDFLAGS",
    "OBJC_INCLUDE_PATH",
    "OBJCPLUS_INCLUDE_PATH",
];

/// Whether the variable `name` may change what is built and is in no key: zig's own (`ZIG_LIB_DIR`) are, and
/// so is the SDK's where the key has no SDK (`sdk`): clang reads it for every Apple target. Whatever
/// the letters' case, which Windows doesn't tell apart.
fn is_unnamed(name: &str, sdk: bool) -> bool {
    let name = name.to_ascii_uppercase();
    name.starts_with("ZIG_") || VARIABLES.contains(&&*name) || !sdk && name == "SDKROOT"
}

/// The key of `req`'s bundle, whose own is `key`, for every checkout. `None` for one that may be made of
/// what no key names: a crate's library (cargo builds it, with whatever its build script reads), sources
/// that ask what the compiler doesn't list, and a compiler that is told more by its environment.
pub(super) fn shared_key(req: &CBuildRequest, key: &str) -> Option<String> {
    let mut h = Sha256::new();
    let mut add = |part: &[u8]| {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part);
    };
    add(key.as_bytes());
    let mut sdk = true;
    for (_, library) in req.manifest.c_source_libraries() {
        if library.crate_dir.is_some() {
            return None;
        }
        let config = library.for_target(req.target);
        // Two of one version may differ: this one's is that of its place.
        if apple_sdk::needed(req.target, &config, &library.links_for(req.target)) {
            add(apple_sdk::find().ok()?.to_str()?.as_bytes());
        } else {
            sdk = false;
        }
    }
    if std::env::vars_os()
        .any(|(name, value)| !value.is_empty() && is_unnamed(&name.to_string_lossy(), sdk))
    {
        return None;
    }
    // Of the pinned version too, but not the one that comes with it.
    if let Some(zig) = std::env::var_os("VELT_ZIG").filter(|z| !z.is_empty()) {
        add(zig.to_str()?.as_bytes());
    }
    let native = files_in(&req.root.join(C_SOURCES_DIR))?;
    // A link, or build output (`native/target`), is in no key and may be included.
    if native.len() != native_files(req.root).ok()?.len() {
        return None;
    }
    for file in native {
        let text = std::fs::read(req.root.join(C_SOURCES_DIR).join(file)).ok()?;
        let has = |word: &str| {
            let same = |at: &[u8]| at.eq_ignore_ascii_case(word.as_bytes());
            text.windows(word.len()).any(same)
        };
        if UNLISTED.iter().any(|word| has(word)) {
            return None;
        }
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Every file below `dir`, relative to it, `/`-separated and sorted. `None` when one is a link.
fn files_in(dir: &Path) -> Option<Vec<String>> {
    let (mut dirs, mut files) = (vec![String::new()], vec![]);
    while let Some(at) = dirs.pop() {
        for entry in std::fs::read_dir(dir.join(&at)).ok()? {
            let entry = entry.ok()?;
            let (name, kind) = (entry.file_name(), entry.file_type().ok()?);
            let name = format!("{at}{}", name.to_str()?);
            match (kind.is_dir(), kind.is_file()) {
                (true, _) => dirs.push(name + "/"),
                (_, true) => files.push(name),
                _ => return None,
            }
        }
    }
    files.sort();
    Some(files)
}

/// The files of the bundle in `dir`, as one text: how many, then each one's name and bytes, with their
/// lengths before them.
pub(super) fn packed(dir: &Path) -> Option<Vec<u8>> {
    let files = files_in(dir)?;
    let mut out = (files.len() as u64).to_le_bytes().to_vec();
    for name in files {
        let bytes = std::fs::read(dir.join(&name)).ok()?;
        for part in [name.as_bytes(), &bytes] {
            out.extend_from_slice(&(part.len() as u64).to_le_bytes());
            out.extend_from_slice(part);
        }
    }
    Some(out)
}

/// Writes the bundle that [`packed`] gave into the new directory `dir`. `None` when it is none.
pub(super) fn unpack(mut from: &[u8], dir: &Path) -> Option<()> {
    let number = |from: &mut &[u8]| {
        let (n, rest) = from.split_at_checked(8)?;
        *from = rest;
        usize::try_from(u64::from_le_bytes(n.try_into().ok()?)).ok()
    };
    let files = number(&mut from)?;
    let mut part = || {
        let len = number(&mut from)?;
        let (part, rest) = from.split_at_checked(len)?;
        from = rest;
        Some(part)
    };
    let mut has_meta = false;
    for _ in 0..files {
        let (name, bytes) = (std::str::from_utf8(part()?).ok()?, part()?);
        let path = Path::new(name);
        if !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return None;
        }
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(path, bytes).ok()?;
        has_meta |= name == META_FILE;
    }
    has_meta.then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Manifest;
    use crate::native::NativeOrigin;

    const MANIFEST: &str = "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"p\", version: \"1.0.0\", native: { c: { tiny: { sources: [\"native/a.c\"] } } } };\n";

    /// The shared key of the package at `root` with `manifest`.
    fn shared(root: &Path, manifest: &str) -> Option<String> {
        shared_key(
            &CBuildRequest {
                root,
                manifest: &Manifest::parse(manifest).unwrap(),
                target: "x86_64-unknown-linux-gnu",
                out: Path::new("unused"),
                origin: NativeOrigin::BuiltFromSource,
                velt_h: None,
                compiling: &|| {},
                first_for_target: &|| {},
                stop: &Default::default(),
                keeps: None,
            },
            "its own",
        )
    }

    #[test]
    fn what_no_key_names_is_not_shared() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let native = root.join("native");
        std::fs::create_dir_all(native.join("inc")).unwrap();
        std::fs::write(root.join("package.velt"), MANIFEST).unwrap();
        std::fs::write(native.join("a.c"), "int a;\n").unwrap();
        std::fs::write(native.join("inc/a.h"), "int b;\n").unwrap();
        let key = shared(root, MANIFEST);
        assert!(key.is_some());
        for asks in [
            "#if __has_include(\"b.h\")\n#endif\n",
            "#ifdef __has_embed\n#endif\n",
            "__asm__(\".include \\\"../out/x.inc\\\"\");\n",
            "__asm__(\".INCLUDE \\\"../out/x.inc\\\"\");\n",
            "__asm__(\".incbin \\\"/etc/x\\\"\");\n",
            "const char *at = __TIMESTAMP__;\n",
        ] {
            std::fs::write(native.join("inc/a.h"), asks).unwrap();
            assert_eq!(shared(root, MANIFEST), None, "{asks}");
        }
        std::fs::write(native.join("inc/a.h"), "").unwrap();
        // Build output isn't shipped and is in no key, but a source may include it.
        std::fs::create_dir(native.join("target")).unwrap();
        std::fs::write(native.join("target/made.h"), "").unwrap();
        assert_eq!(shared(root, MANIFEST), None);
        std::fs::remove_dir_all(native.join("target")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/hosts", native.join("link.h")).unwrap();
            assert_eq!(shared(root, MANIFEST), None);
            std::fs::remove_file(native.join("link.h")).unwrap();
        }
        assert_eq!(shared(root, MANIFEST), key);
        let of_crate = MANIFEST.replace("sources: [\"native/a.c\"]", "crate: \"native/r\"");
        assert_eq!(shared(root, &of_crate), None);
        for name in ["ZIG_LIB_DIR", "zig_lib_dir", "CPLUS_INCLUDE_PATH"] {
            assert!(is_unnamed(name, true), "{name}");
        }
        assert!(!is_unnamed("PATH", false) && !is_unnamed("CPATH", false));
        // In the key where a library is built against it.
        assert!(is_unnamed("SDKROOT", false) && !is_unnamed("SDKROOT", true));
    }

    #[test]
    fn a_kept_bundle_is_whole_or_none() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        std::fs::create_dir_all(from.join("shared")).unwrap();
        std::fs::write(from.join("shared/lib.so"), [0, 255, 1]).unwrap();
        std::fs::write(from.join(META_FILE), "{}").unwrap();
        let bundle = packed(&from).unwrap();
        assert_eq!(unpack(&bundle, &to), Some(()));
        assert_eq!(packed(&to).unwrap(), bundle);
        for cut in 0..bundle.len() {
            let into = tmp.path().join("cut");
            assert_eq!(unpack(&bundle[..cut], &into), None, "{cut}");
        }
        let outside = |name: &str| {
            let mut one = 1u64.to_le_bytes().to_vec();
            one.extend_from_slice(&(name.len() as u64).to_le_bytes());
            one.extend_from_slice(name.as_bytes());
            one.extend_from_slice(&0u64.to_le_bytes());
            unpack(&one, &tmp.path().join("in/side"))
        };
        assert_eq!((outside("../x"), outside("/x")), (None, None));
        assert!(!tmp.path().join("in/x").exists());
    }
}
