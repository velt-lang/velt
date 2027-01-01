//! The C libraries packages build from `sources` in a link (docs/internals/design/c-ffi.md "Where
//! libraries come from"): a static library goes with the program's objects; a shared library is
//! linked by `-l` name with an rpath on Unix, or by its import library on Windows, where the DLL
//! is then copied beside the executable.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// One C library of a package in a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeLink {
    /// The shared library (`.so`, `.dylib`, `.dll`).
    pub shared: PathBuf,
    /// Windows: the import library of `shared`.
    pub import_lib: Option<PathBuf>,
    /// Link this static library instead of `shared` (Linux and macOS release builds; `None`
    /// links `shared`).
    pub static_obj: Option<PathBuf>,
}

/// Every file the link will use exists.
pub(crate) fn check_files(native: &[NativeLink]) -> Result<(), String> {
    for n in native {
        let file = n.static_obj.as_ref().unwrap_or(&n.shared);
        if !file.is_file() {
            return Err(format!("native library not found: {}", file.display()));
        }
    }
    Ok(())
}

/// `link.exe` arguments: each library's import library.
pub(crate) fn msvc_args(native: &[NativeLink]) -> Result<Vec<OsString>, String> {
    native
        .iter()
        .map(|n| {
            n.import_lib.as_ref().map(OsString::from).ok_or_else(|| {
                format!(
                    "native library {} has no import library",
                    n.shared.display()
                )
            })
        })
        .collect()
}

/// Windows: copy each DLL beside the executable.
pub(crate) fn place_dlls(native: &[NativeLink], output: &Path) -> Result<(), String> {
    for n in native {
        crate::shared::place_file(&n.shared, output)?;
    }
    Ok(())
}

/// The static libraries (linked like the program's own objects).
pub(crate) fn static_objects(native: &[NativeLink]) -> impl Iterator<Item = OsString> + '_ {
    native
        .iter()
        .filter_map(|n| n.static_obj.as_ref())
        .map(OsString::from)
}

/// Whether an ELF program records all its C libraries, needed or not: a shared library of
/// `native` doesn't name the system libraries it calls itself (`links` in a manifest), and the
/// linker, asked for the needed ones only, looks at the program's own calls.
pub(crate) fn records_all(native: &[NativeLink]) -> bool {
    native.iter().any(|n| n.static_obj.is_none())
}

/// The C libraries of `declare c` functions (`c_libs`) beyond `covered`, each once.
pub(crate) fn c_lib_args(c_libs: &[String], covered: &[&str]) -> Vec<OsString> {
    let covered = lib_units(covered.iter().copied());
    let mut seen: Vec<Vec<&str>> = Vec::new();
    for unit in lib_units(c_libs.iter().map(String::as_str)) {
        if !covered.contains(&unit) && !seen.contains(&unit) {
            seen.push(unit);
        }
    }
    seen.into_iter().flatten().map(OsString::from).collect()
}

/// Linker arguments grouped into libraries: `-framework` with its name, anything else alone.
fn lib_units<'a>(args: impl Iterator<Item = &'a str>) -> Vec<Vec<&'a str>> {
    let mut units: Vec<Vec<&str>> = Vec::new();
    let mut args = args.peekable();
    while let Some(a) = args.next() {
        match (a, args.peek()) {
            ("-framework", Some(name)) => {
                units.push(vec![a, name]);
                args.next();
            }
            _ => units.push(vec![a]),
        }
    }
    units
}

/// `cc` arguments for the libraries linked as shared libraries.
pub(crate) fn unix_shared_args(native: &[NativeLink]) -> Vec<OsString> {
    native
        .iter()
        .filter(|n| n.static_obj.is_none())
        .flat_map(|n| crate::shared::unix_lib_args(&n.shared))
        .collect()
}

/// The bundled lld's arguments for the libraries linked as shared libraries.
pub(crate) fn lld_shared_args(native: &[NativeLink]) -> Vec<OsString> {
    native
        .iter()
        .filter(|n| n.static_obj.is_none())
        .flat_map(|n| crate::shared::lld_shared_lib_args(&n.shared))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{msvc_args as link_msvc_args, unix_args, LinkRequest, TargetOs};

    #[test]
    fn native_libraries_in_unix_and_msvc_args() {
        let objs = [PathBuf::from("p.o")];
        let native = [
            NativeLink {
                shared: PathBuf::from("/c/a/libvelt_c_a__x.so"),
                import_lib: None,
                static_obj: Some(PathBuf::from("/c/a/libvelt_c_a__x.a")),
            },
            NativeLink {
                shared: PathBuf::from("/c/b/libvelt_c_b__y.so"),
                import_lib: None,
                static_obj: None,
            },
        ];
        let req = LinkRequest {
            target: "x86_64-unknown-linux-gnu",
            objects: &objs,
            runtime_lib: Path::new("libvelt_support.a"),
            output: Path::new("out"),
            release: true,
            native: &native,
            c_libs: &[],
            library: None,
        };
        let a: Vec<String> = unix_args(&req, TargetOs::Linux)
            .unwrap()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        // The static library goes with the program's objects; the shared one by `-l` name.
        let static_lib = "/c/a/libvelt_c_a__x.a";
        assert!(pos("p.o") < pos(static_lib) && pos(static_lib) < pos("libvelt_support.a"));
        assert!(pos("-lvelt_c_b__y") < pos("libvelt_support.a"));
        assert!(!a.iter().any(|x| x.contains("velt_c_a__x.so")));
        // A shared library of a package's: the program keeps the shared unwinder, and the
        // package's library is linked whether or not it looks needed.
        assert!(a.contains(&"-lgcc_s".to_string()) && !a.contains(&"-static-libgcc".to_string()));
        assert!(pos("-lvelt_c_b__y") < pos("-Wl,--as-needed"));

        // The system libraries that shared library calls are recorded, whether or not the
        // program calls them; with static ones only, just the needed.
        let c_libs = ["-lz".to_string(), "-ldl".to_string()];
        let linux = |native: &[NativeLink]| -> Vec<String> {
            let req = LinkRequest {
                target: req.target,
                objects: &objs,
                runtime_lib: req.runtime_lib,
                output: req.output,
                release: false,
                native,
                c_libs: &c_libs,
                library: None,
            };
            let args = unix_args(&req, TargetOs::Linux).unwrap();
            args.iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect()
        };
        let first = |a: &[String], s: &str| a.iter().position(|x| x == s).unwrap();
        let a = linux(&native);
        for lib in ["-lz", "-ldl"] {
            assert!(first(&a, "-Wl,--no-as-needed") < first(&a, lib));
            assert!(first(&a, lib) < first(&a, "-Wl,--as-needed"));
        }
        let a = linux(&native[..1]);
        assert!(first(&a, "-Wl,--as-needed") < first(&a, "-lz"));

        let dll = [NativeLink {
            shared: PathBuf::from("C:/c/b/b.dll"),
            import_lib: Some(PathBuf::from("C:/c/b/b.dll.lib")),
            static_obj: None,
        }];
        let req = LinkRequest {
            target: "x86_64-pc-windows-msvc",
            runtime_lib: Path::new("velt_support.lib"),
            native: &dll,
            c_libs: &[],
            library: None,
            ..req
        };
        let a: Vec<String> = link_msvc_args(&req)
            .unwrap()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            a.iter().position(|x| x == "C:/c/b/b.dll.lib")
                < a.iter().position(|x| x == "velt_support.lib")
        );
    }
}
