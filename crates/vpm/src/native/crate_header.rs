//! The C header of a Rust `crate` library without `headers` (docs/internals/design/c-ffi.md
//! "Where libraries come from"): cbindgen writes it from the crate's `extern "C"` functions,
//! `#[repr(C)]` types and `#[no_mangle]` statics into the package's
//! `target/velt-native/headers/<library>.h`, and the declarations are checked against it as
//! against a header the package lists. It is written again only when a file of the crate changes
//! (a key beside it), so a `velt check` with nothing changed runs neither cbindgen nor cargo.
//!
//! The header is the package author's: a package that others install ships the record of the
//! check (`c-headers.json`), not this file.

use std::path::Path;

use sha2::{Digest, Sha256};

use super::c_build::native_files;
use crate::manifest::CLibraryConfig;

/// Where the generated headers are, relative to the package root: under `target/`, which a
/// package never ships.
pub const GENERATED_DIR: &str = "target/velt-native/headers";

/// The generated header of library `lib`, relative to the package root.
pub fn generated_path(lib: &str) -> String {
    format!("{GENERATED_DIR}/{lib}.h")
}

/// Whether `path` (relative to the package root, as listed) is a generated header.
pub fn is_generated(path: &str) -> bool {
    path.strip_prefix(GENERATED_DIR)
        .is_some_and(|rest| rest.starts_with('/'))
}

impl CLibraryConfig {
    /// The headers library `name`'s declarations are checked against: the ones it lists, else
    /// for a crate its generated header, else none.
    pub fn checked_headers(&self, name: &str) -> Vec<String> {
        self.checked_headers_in(name, GENERATED_DIR)
    }

    /// [`CLibraryConfig::checked_headers`] where the generated ones are in `dir`.
    pub fn checked_headers_in(&self, name: &str, dir: &str) -> Vec<String> {
        match self.has_generated_header() {
            true => vec![format!("{dir}/{name}.h")],
            false => self.headers.clone(),
        }
    }

    /// Whether the library is a crate whose header is written from it.
    pub fn has_generated_header(&self) -> bool {
        self.crate_dir.is_some() && self.headers.is_empty() && !self.unchecked
    }
}

/// Write the header of each crate library of the package at `root` that lists no `headers` into `out`
/// ([`GENERATED_DIR`] in the package, or a directory elsewhere for one whose files must stay as they
/// were fetched), unless it is current. `Err` names the library and says why.
pub fn generate_all<'a>(
    root: &Path,
    out: &Path,
    libraries: impl IntoIterator<Item = (&'a String, &'a CLibraryConfig)>,
) -> Result<(), String> {
    for (name, lib) in libraries {
        let Some(dir) = &lib.crate_dir else { continue };
        if !lib.has_generated_header() {
            continue;
        }
        generate(root, &out.join(format!("{name}.h")), name, dir)
            .map_err(|e| format!("C library `{name}`: {e}"))?;
    }
    Ok(())
}

/// Write library `lib`'s header `out` from the crate at `dir` (under `root`), unless its key says it is
/// current.
fn generate(root: &Path, out: &Path, lib: &str, dir: &str) -> Result<(), String> {
    let key_file = out.with_extension("key");
    let key = key(root, dir)?;
    if out.is_file() && std::fs::read_to_string(&key_file).ok().as_deref() == Some(&key) {
        return Ok(());
    }
    let crate_root = root.join(dir);
    // cbindgen runs `cargo metadata`, which may write the crate's `Cargo.lock` (a stale one
    // brought up to date, a current one given cargo's header): a check leaves the package's
    // sources as they are. A stale lockfile is refused as the build refuses it (`--locked`),
    // and the lockfile's bytes are put back after cbindgen.
    let lock_file = crate_root.join("Cargo.lock");
    let lock = std::fs::read(&lock_file).map_err(|_| {
        format!("crate `{dir}` has no `Cargo.lock`: a crate library is built with `cargo --locked` from both")
    })?;
    super::crate_build::check_lockfile(&crate_root, dir)?;
    let config = cbindgen::Config {
        language: cbindgen::Language::C,
        include_guard: Some(format!(
            "VELT_GENERATED_{}_H",
            lib.replace('-', "_").to_uppercase()
        )),
        autogen_warning: Some(format!(
            "/* Written by velt from the crate `{dir}` (cbindgen); not to be edited. */"
        )),
        usize_is_size_t: true,
        // A `velt_native::Completion<R>` parameter is velt.h's `VeltCompletion *`: cbindgen reads
        // that crate (only it) to see through the transparent wrapper, and the header takes the
        // opaque struct from `<velt.h>` (on the header check's include path) rather than
        // defining it.
        sys_includes: vec!["velt.h".to_string()],
        parse: cbindgen::ParseConfig {
            parse_deps: true,
            include: Some(vec!["velt_native".to_string()]),
            ..Default::default()
        },
        export: cbindgen::ExportConfig {
            // cbindgen writes only the types reachable from a function or static, and
            // `Completion<R>` hides its `R` (a call's result) from it.
            include: c_types(root, dir),
            exclude: vec!["VeltCompletion".to_string()],
            ..Default::default()
        },
        ..Default::default()
    };
    let bindings = cbindgen::Builder::new()
        .with_config(config)
        .with_crate(&crate_root)
        .with_lockfile(&lock_file)
        .generate();
    if std::fs::read(&lock_file).ok().as_ref() != Some(&lock) {
        std::fs::write(&lock_file, &lock)
            .map_err(|e| format!("cannot write `{}` back: {e}", lock_file.display()))?;
    }
    let bindings =
        bindings.map_err(|e| format!("cannot write the header of crate `{dir}`: {e}"))?;
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create `{}`: {e}", parent.display()))?;
    }
    bindings.write_to_file(out);
    if !out.is_file() {
        return Err(format!("cannot write `{}`", out.display()));
    }
    // Best effort: without it the next check writes the header again.
    let _ = std::fs::write(&key_file, key);
    Ok(())
}

/// The names of the public types with a `#[repr(..)]` in the crate at `dir`'s `.rs` files (inline
/// modules too), sorted. A file that doesn't parse adds none: cbindgen reports it.
fn c_types(root: &Path, dir: &str) -> Vec<String> {
    fn walk(items: &[syn::Item], out: &mut Vec<String>) {
        for item in items {
            let (vis, attrs, name) = match item {
                syn::Item::Struct(s) => (&s.vis, &s.attrs, &s.ident),
                syn::Item::Enum(e) => (&e.vis, &e.attrs, &e.ident),
                syn::Item::Union(u) => (&u.vis, &u.attrs, &u.ident),
                syn::Item::Mod(m) => {
                    if let Some((_, inner)) = &m.content {
                        walk(inner, out);
                    }
                    continue;
                }
                _ => continue,
            };
            if matches!(vis, syn::Visibility::Public(_))
                && attrs.iter().any(|a| a.path().is_ident("repr"))
            {
                out.push(name.to_string());
            }
        }
    }
    let prefix = format!("{dir}/");
    let mut out = Vec::new();
    for file in native_files(root).unwrap_or_default() {
        if !file.starts_with(&prefix) || !file.ends_with(".rs") {
            continue;
        }
        let parsed = std::fs::read_to_string(root.join(&file))
            .ok()
            .and_then(|text| syn::parse_file(&text).ok());
        if let Some(parsed) = parsed {
            walk(&parsed.items, &mut out);
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A hash of what the header is written from: cbindgen's version and every file of the crate.
fn key(root: &Path, dir: &str) -> Result<String, String> {
    let mut h = Sha256::new();
    h.update(CBINDGEN.as_bytes());
    let prefix = format!("{dir}/");
    for file in native_files(root)?
        .iter()
        .filter(|f| f.starts_with(&prefix))
    {
        h.update((file.len() as u64).to_le_bytes());
        h.update(file.as_bytes());
        let path = root.join(file);
        let bytes =
            std::fs::read(&path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The cbindgen this velt writes headers with, in the key: a newer one may write them otherwise.
const CBINDGEN: &str = "cbindgen 0.29";

#[cfg(test)]
mod tests {
    use super::*;

    /// A crate's function that takes a `velt_native::Completion<R>` is declared with velt.h's
    /// `VeltCompletion *` (through the typedefs cbindgen writes for the wrapper).
    #[test]
    fn a_completion_of_velt_native_is_a_velt_completion_pointer() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("package.velt"),
            "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"p\", version: \"1.0.0\", native: { c: { md: { crate: \"native/md\" } } } };
",
        )
        .unwrap();
        let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/rust/velt_native");
        let vendored = root.join("native/velt_native");
        std::fs::create_dir_all(vendored.join("src")).unwrap();
        for f in ["Cargo.toml", "Cargo.lock", "src/lib.rs"] {
            std::fs::copy(sdk.join(f), vendored.join(f)).unwrap();
        }
        let dir = root.join("native/md");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"md\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nvelt_native = { path = \"../velt_native\" }\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"md\"\nversion = \"0.1.0\"\ndependencies = [\n \"velt_native\",\n]\n\n[[package]]\nname = \"velt_native\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "use velt_native::{Completion, Text};\n\n#[no_mangle]\npub extern \"C\" fn md_sum(a: i64, done: Completion<i64>) { done.complete(a) }\n\n#[no_mangle]\npub extern \"C\" fn md_text(done: Completion<Text>) { done.complete(\"\") }\n\n#[no_mangle]\npub extern \"C\" fn md_raw(done: *mut velt_native::VeltCompletion) { let _ = done; }\n\n/// Only a completion's result: no signature names it.\n#[repr(C)]\npub struct MdPoint { pub x: f64, pub y: i32 }\n\n#[no_mangle]\npub extern \"C\" fn md_point(done: Completion<MdPoint>) { let _ = done; }\n\npub mod inner {\n    #[repr(C)]\n    pub struct MdInner { pub a: i32 }\n}\n",
        )
        .unwrap();
        generate(root, &root.join(generated_path("md")), "md", "native/md").unwrap();
        let text = std::fs::read_to_string(root.join("target/velt-native/headers/md.h")).unwrap();
        for want in [
            "#include <velt.h>",
            "typedef VeltCompletion *Completion_i64;",
            "typedef VeltCompletion *Completion_Text;",
            "void md_sum(int64_t a, Completion_i64 done);",
            "void md_text(Completion_Text done);",
            "void md_raw(VeltCompletion *done);",
            "} MdPoint;",
            "} MdInner;",
        ] {
            assert!(
                text.contains(want),
                "{want}
{text}"
            );
        }
        // velt.h's, not defined again; and nothing else of velt_native's is written.
        assert!(!text.contains("struct VeltCompletion"), "{text}");
        assert!(!text.contains("VeltBytes"), "{text}");
    }

    #[test]
    fn a_crate_without_headers_is_checked_against_its_generated_one() {
        let lib = |crate_dir: Option<&str>, headers: &[&str], unchecked: bool| CLibraryConfig {
            crate_dir: crate_dir.map(str::to_string),
            headers: headers.iter().map(|h| h.to_string()).collect(),
            unchecked,
            ..CLibraryConfig::default()
        };
        assert_eq!(
            lib(Some("native/md"), &[], false).checked_headers("md"),
            ["target/velt-native/headers/md.h"]
        );
        assert_eq!(
            lib(Some("native/md"), &["native/md.h"], false).checked_headers("md"),
            ["native/md.h"]
        );
        assert!(lib(Some("native/md"), &[], true)
            .checked_headers("md")
            .is_empty());
        assert!(lib(None, &[], false).checked_headers("md").is_empty());
        assert!(is_generated("target/velt-native/headers/md.h"));
        assert!(!is_generated("native/md.h"));
        assert!(!is_generated("target/velt-native/headersx/md.h"));
    }

    /// cbindgen writes the crate's functions, statics and `#[repr(C)]` structs, and a second
    /// call with nothing changed keeps the file.
    #[test]
    fn the_header_is_written_from_the_crate_and_kept_while_it_is_current() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let dir = root.join("native/md");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            root.join("package.velt"),
            "import type { Package } from \"velt/package\";\nexport const pkg: Package = { name: \"p\", version: \"1.0.0\", native: { c: { md: { crate: \"native/md\" } } } };\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"md\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"md\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "#[repr(C)]\npub struct MdPair { pub a: i32, pub b: f64 }\n\n#[no_mangle]\npub static mut md_counter: i32 = 0;\n\n#[no_mangle]\npub extern \"C\" fn md_len(s: *const u8, n: usize) -> usize { let _ = s; n }\n\n#[no_mangle]\npub extern \"C\" fn md_pair(p: *mut MdPair) -> i32 { let _ = p; 0 }\n\nfn md_private() {}\n",
        )
        .unwrap();
        let libs = [(
            "md".to_string(),
            CLibraryConfig {
                crate_dir: Some("native/md".into()),
                ..CLibraryConfig::default()
            },
        )];
        let all = || {
            generate_all(
                root,
                &root.join(GENERATED_DIR),
                libs.iter().map(|(n, l)| (n, l)),
            )
        };
        all().unwrap();
        let header = root.join("target/velt-native/headers/md.h");
        let text = std::fs::read_to_string(&header).unwrap();
        for want in [
            "size_t md_len(const uint8_t *s, size_t n);",
            "int32_t md_pair(struct MdPair *p);",
            "extern int32_t md_counter;",
            "int32_t a;",
        ] {
            assert!(text.contains(want), "{want}\n{text}");
        }
        assert!(!text.contains("md_private"), "{text}");
        // Current: not written again.
        std::fs::write(&header, "kept").unwrap();
        all().unwrap();
        assert_eq!(std::fs::read_to_string(&header).unwrap(), "kept");
        // A changed crate writes it again.
        let lib_rs = dir.join("src/lib.rs");
        let more = std::fs::read_to_string(&lib_rs).unwrap()
            + "\n#[no_mangle]\npub extern \"C\" fn md_more() -> bool { true }\n";
        std::fs::write(&lib_rs, more).unwrap();
        all().unwrap();
        let text = std::fs::read_to_string(&header).unwrap();
        assert!(text.contains("bool md_more(void);"), "{text}");
        // The lockfile (current, without cargo's header) is as the author wrote it.
        assert_eq!(
            std::fs::read_to_string(dir.join("Cargo.lock")).unwrap(),
            "version = 4

[[package]]
name = \"md\"
version = \"0.1.0\"
"
        );

        // A stale lockfile is refused, not brought up to date, and no header is written.
        std::fs::remove_file(&header).unwrap();
        let manifest = dir.join("Cargo.toml");
        let newer = std::fs::read_to_string(&manifest)
            .unwrap()
            .replace("0.1.0", "0.2.0");
        std::fs::write(&manifest, newer).unwrap();
        let e = all().unwrap_err();
        assert!(e.contains("C library `md`"), "{e}");
        assert!(e.contains("`cargo metadata --locked` failed"), "{e}");
        assert_eq!(
            std::fs::read_to_string(dir.join("Cargo.lock")).unwrap(),
            "version = 4

[[package]]
name = \"md\"
version = \"0.1.0\"
"
        );
        assert!(!header.exists());

        // A crate without its lockfile is refused before cargo runs (and none is written).
        std::fs::remove_file(dir.join("Cargo.lock")).unwrap();
        let e = all().unwrap_err();
        assert!(e.contains("has no `Cargo.lock`"), "{e}");
        assert!(!dir.join("Cargo.lock").exists());
    }
}
