//! The shared library `velt dev` loads std's prebuilt hook modules from (veltc
//! `std_cache/prebuilt_jit.rs`): their objects linked once into a library whose undefined
//! symbols (mimalloc's `mi_*`, the process statics' words, the C library's) the loader resolves
//! in the running `velt`, which exports them for it (veltc `build.rs`). Nothing else is linked
//! in: no runtime, no start-up objects, so the library calls the allocator `velt` itself runs on.
//!
//! The linker is the one a debug build of the host uses ([`crate::linker_report`]): the bundled
//! lld, else the system's `cc` (or `$VELT_LINKER`).
//!
//! On Windows the library is a DLL, and a DLL's undefined symbols must all be resolved when it is
//! linked: against an import library of `velt.exe`, made first from the module-definition file
//! `velt.exe` was linked with ([`HookHost`], veltc `build.rs`), and the C library's. Nothing
//! exports a DLL's symbols by default, so each `velt_hook_*` entry point the objects define gets an
//! `/EXPORT:`. `/NOENTRY`: no start-up code runs (the kit's `velt_crt_dll.obj` gives only the
//! symbols the compiler's code names, `_fltused` and the stack cookie).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{LinkerReport, TargetOs};

/// What a hook library imports from the program that loads it, on Windows: the program's file
/// name (the module the loader finds the imports in) and its module-definition file (`EXPORTS`
/// and the symbols, as veltc's `velt.def`).
pub struct HookHost<'a> {
    pub module: &'a str,
    pub exports: &'a str,
}

/// The file name a hook library has on `os`: the loader of each takes any name, but Windows
/// adds `.dll` to a name without an extension.
pub fn hook_library_extension(os: TargetOs) -> &'static str {
    match os {
        TargetOs::Windows => "dll",
        TargetOs::MacOs => "dylib",
        TargetOs::Linux => "so",
    }
}

/// Link `objects` (compiled for `target`, the host) into the shared library `out`, whose
/// undefined symbols `host` defines (read on Windows only, module docs).
pub fn link_hook_library(
    target: &str,
    objects: &[PathBuf],
    host: &HookHost,
    out: &Path,
) -> Result<(), String> {
    let os =
        TargetOs::from_triple(target).ok_or_else(|| format!("no hook library for `{target}`"))?;
    if matches!(os, TargetOs::Windows) {
        return windows::link(target, objects, host, out);
    }
    let (cmd, driver) = match crate::linker_report(target)? {
        LinkerReport::Bundled { lld, .. } if matches!(os, TargetOs::Linux) => {
            let mut cmd = Command::new(lld);
            cmd.args(["-flavor", "gnu", "--threads=1"]);
            (cmd, false)
        }
        LinkerReport::System { program, .. } => (Command::new(program), true),
        // macOS: the system's driver knows the SDK's platform arguments, which lld needs.
        LinkerReport::Bundled { .. } => (Command::new("cc"), true),
    };
    crate::run_linker(command(cmd, driver, os, objects, out))
}

/// `cmd` (a linker, or with `driver` a C compiler driver; both take these arguments) completed for
/// linking `objects` into `out` on `os`.
fn command(
    mut cmd: Command,
    driver: bool,
    os: TargetOs,
    objects: &[PathBuf],
    out: &Path,
) -> Command {
    let mut args: Vec<OsString> = vec!["-shared".into()];
    if driver {
        // No C start-up files (`crti.o`, `crtbeginS.o`): the library is std's objects alone, with
        // no initializers or finalizers of its own.
        args.push("-nostartfiles".into());
    }
    if matches!(os, TargetOs::MacOs) {
        // The runtime's symbols are `velt`'s, found when the library is loaded.
        args.extend(["-undefined".into(), "dynamic_lookup".into()]);
    }
    args.push("-o".into());
    args.push(out.as_os_str().to_owned());
    args.extend(objects.iter().map(|o| o.as_os_str().to_owned()));
    cmd.args(args);
    cmd
}

/// The DLL of the hook library on Windows (module docs).
mod windows {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use object::{Object, ObjectSymbol};

    use super::HookHost;
    use crate::LinkerReport;

    /// The prefix of the entry points a hook library exports (velt_common `prebuilt::symbol`).
    const ENTRY_PREFIX: &str = "velt_hook_";

    /// Makes a linker command, once per run.
    type MakeLinker = Box<dyn Fn() -> Command>;

    /// How to start the linker (once per run), and the directory of the kit's libraries (the
    /// bundled lld's), or none (the system's `link.exe`, which finds the MSVC libraries itself).
    fn linker(target: &str) -> Result<(MakeLinker, Option<PathBuf>), String> {
        match crate::linker_report(target)? {
            LinkerReport::Bundled { lld, kit } => {
                let make = move || {
                    let mut cmd = Command::new(&lld);
                    cmd.args(["-flavor", "link"]);
                    cmd
                };
                Ok((Box::new(make), Some(kit)))
            }
            LinkerReport::System { .. } => {
                let target = target.to_string();
                crate::system::msvc_linker(&target)?;
                let make = move || {
                    crate::system::msvc_linker(&target).unwrap_or_else(|_| Command::new("link.exe"))
                };
                Ok((Box::new(make), None))
            }
        }
    }

    /// The `/machine:` of `target`.
    fn machine(target: &str) -> &'static str {
        match target.starts_with("aarch64") {
            true => "arm64",
            false => "x64",
        }
    }

    pub(super) fn link(
        target: &str,
        objects: &[PathBuf],
        host: &HookHost,
        out: &Path,
    ) -> Result<(), String> {
        let (linker, kit) = linker(target)?;
        let def = out.with_extension("host.def");
        let imports = out.with_extension("host.lib");
        let text = format!("LIBRARY \"{}\"\n{}", host.module, host.exports);
        std::fs::write(&def, text).map_err(|e| format!("{}: {e}", def.display()))?;
        let mut lib = linker();
        lib.args(import_library_args(target, &def, &imports));
        let made = crate::run_linker(lib);
        let _ = std::fs::remove_file(&def);
        made?;
        let entries = entry_points(objects)?;
        let runtime = crate::find_runtime_lib(target)?;
        let named = named_objects(objects, out)?;
        let mut cmd = linker();
        cmd.args(dll_args(
            &named,
            &entries,
            &imports,
            &runtime,
            kit.as_deref(),
            out,
        ));
        let linked = crate::run_linker(cmd);
        for o in named.iter().filter(|o| !objects.contains(o)) {
            let _ = std::fs::remove_file(o);
        }
        let _ = std::fs::remove_file(&imports);
        // The linker's by-products of a DLL: its export file and import library.
        let _ = std::fs::remove_file(out.with_extension("exp"));
        let _ = std::fs::remove_file(out.with_extension("lib"));
        linked
    }

    /// The arguments that make the import library `out` of the module-definition file `def`.
    pub(super) fn import_library_args(target: &str, def: &Path, out: &Path) -> Vec<OsString> {
        vec![
            "/lib".into(),
            "/nologo".into(),
            format!("/machine:{}", machine(target)).into(),
            arg("/def:", def),
            arg("/out:", out),
        ]
    }

    /// The arguments of the DLL's link: `objects` with `/EXPORT:` for each of `entries`, the
    /// host's import library `imports` before the runtime library `runtime` (mimalloc's functions
    /// are the host's, only the compiler's helpers come from `runtime`), and the C library's import
    /// libraries: the kit's in `kit`, else the system's.
    pub(super) fn dll_args(
        objects: &[PathBuf],
        entries: &[String],
        imports: &Path,
        runtime: &Path,
        kit: Option<&Path>,
        out: &Path,
    ) -> Vec<OsString> {
        let mut args: Vec<OsString> = ["/NOLOGO", "/DLL", "/NOENTRY", "/INCREMENTAL:NO"]
            .map(OsString::from)
            .into();
        args.push(crate::system::WINDOWS_LOCAL_IMPORTS.into());
        args.push(arg("/OUT:", out));
        args.extend(
            entries
                .iter()
                .map(|e| OsString::from(format!("/EXPORT:{e}"))),
        );
        if let Some(kit) = kit {
            args.push("/NODEFAULTLIB".into());
            args.push(arg("/LIBPATH:", kit));
            args.push(kit.join("velt_crt_dll.obj").into());
        }
        args.extend(objects.iter().map(|o| o.as_os_str().to_owned()));
        args.push(imports.as_os_str().to_owned());
        args.push(runtime.as_os_str().to_owned());
        match kit {
            Some(_) => args.extend(crate::kit::windows_link_libs().map(OsString::from)),
            None => {
                args.extend(
                    crate::system::windows_native_libs()
                        .iter()
                        .map(OsString::from),
                );
                // `msvcrt.lib` names these through `/DEFAULTLIB` in its start-up objects, which a
                // DLL without an entry point never takes: `memcpy` and `memset` are vcruntime's,
                // `abort` and `calloc` the Universal CRT's.
                args.extend(["vcruntime.lib", "ucrt.lib"].map(OsString::from));
            }
        }
        args
    }

    /// `objects` under names the linker takes as objects: one without an extension (the build
    /// cache's files) is linked to a `.obj` beside `out` (copied where it can't be), as
    /// `link.exe` adds `.obj` to an input file's name that has none.
    fn named_objects(objects: &[PathBuf], out: &Path) -> Result<Vec<PathBuf>, String> {
        let dir = out.parent().unwrap_or(Path::new("."));
        let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned());
        let stem = stem.unwrap_or_default();
        let mut named = Vec::with_capacity(objects.len());
        for (i, o) in objects.iter().enumerate() {
            if o.extension().is_some() {
                named.push(o.clone());
                continue;
            }
            let to = dir.join(format!("{stem}.{i}.obj"));
            let _ = std::fs::remove_file(&to);
            std::fs::hard_link(o, &to)
                .or_else(|_| std::fs::copy(o, &to).map(drop))
                .map_err(|e| format!("{}: {e}", o.display()))?;
            named.push(to);
        }
        Ok(named)
    }

    /// The `velt_hook_*` entry points `objects` define, in order, once each.
    fn entry_points(objects: &[PathBuf]) -> Result<Vec<String>, String> {
        let mut entries: Vec<String> = vec![];
        for path in objects {
            let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let file =
                object::File::parse(&*data).map_err(|e| format!("{}: {e}", path.display()))?;
            for sym in file.symbols() {
                let Ok(name) = sym.name() else { continue };
                if sym.is_definition() && sym.is_global() && name.starts_with(ENTRY_PREFIX) {
                    entries.push(name.to_string());
                }
            }
        }
        entries.sort_unstable();
        entries.dedup();
        Ok(entries)
    }

    fn arg(prefix: &str, path: &Path) -> OsString {
        let mut a = OsString::from(prefix);
        a.push(path);
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(cmd: &Command) -> Vec<String> {
        cmd.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn links_a_shared_library_of_the_objects_alone() {
        let objects = [PathBuf::from("a.o"), PathBuf::from("b.o")];
        let out = Path::new("h.so");
        let lld = command(Command::new("lld"), false, TargetOs::Linux, &objects, out);
        assert_eq!(args(&lld), ["-shared", "-o", "h.so", "a.o", "b.o"]);
        // A C compiler driver adds no start-up files either.
        let cc = command(Command::new("cc"), true, TargetOs::Linux, &objects, out);
        assert_eq!(
            args(&cc),
            ["-shared", "-nostartfiles", "-o", "h.so", "a.o", "b.o"]
        );
    }

    #[test]
    fn leaves_the_runtime_to_the_loader_on_macos() {
        let objects = [PathBuf::from("a.o")];
        let out = Path::new("h.dylib");
        let cmd = command(Command::new("cc"), true, TargetOs::MacOs, &objects, out);
        assert_eq!(
            args(&cmd),
            [
                "-shared",
                "-nostartfiles",
                "-undefined",
                "dynamic_lookup",
                "-o",
                "h.dylib",
                "a.o"
            ]
        );
    }

    /// The import library of `velt.exe` is made from its module-definition file, for the machine.
    #[test]
    fn windows_makes_the_host_s_import_library() {
        let a = windows::import_library_args(
            "aarch64-pc-windows-msvc",
            Path::new("h.host.def"),
            Path::new("h.host.lib"),
        );
        let a: Vec<String> = a.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            a,
            [
                "/lib",
                "/nologo",
                "/machine:arm64",
                "/def:h.host.def",
                "/out:h.host.lib"
            ]
        );
    }

    /// A DLL with no entry point, exporting each entry point, whose `mi_*` come from the host's
    /// import library (before the runtime library) and whose C library is the kit's.
    #[test]
    fn windows_links_a_dll_against_the_host() {
        let objects = [PathBuf::from("a.obj")];
        let entries = ["velt_hook_one".to_string(), "velt_hook_two".to_string()];
        let a = windows::dll_args(
            &objects,
            &entries,
            Path::new("h.host.lib"),
            Path::new("velt_support.lib"),
            Some(Path::new("K")),
            Path::new("h.dll"),
        );
        let a: Vec<String> = a.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let pos = |x: &str| {
            (a.iter())
                .position(|y| y == x)
                .unwrap_or_else(|| panic!("no {x} in {a:?}"))
        };
        for item in [
            "/DLL",
            "/NOENTRY",
            "/NODEFAULTLIB",
            "/IGNORE:4217",
            "/OUT:h.dll",
        ] {
            pos(item);
        }
        pos("/EXPORT:velt_hook_one");
        pos("/EXPORT:velt_hook_two");
        assert!(pos("a.obj") < pos("h.host.lib"));
        assert!(pos("h.host.lib") < pos("velt_support.lib"));
        assert!(pos("velt_support.lib") < pos("kernel32.lib"));
        // The system's linker takes the MSVC libraries instead of the kit's.
        let a = windows::dll_args(
            &objects,
            &entries,
            Path::new("h.host.lib"),
            Path::new("velt_support.lib"),
            None,
            Path::new("h.dll"),
        );
        let a: Vec<String> = a.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(a.contains(&"msvcrt.lib".to_string()), "{a:?}");
        assert!(!a.contains(&"/NODEFAULTLIB".to_string()), "{a:?}");
    }
}
