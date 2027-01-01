//! The shared library `velt dev` loads std's prebuilt hook modules from (veltc
//! `std_cache/prebuilt_jit.rs`): their objects linked once into a library whose undefined
//! symbols (mimalloc's `mi_*`, the process statics' words, the C library's) the loader resolves
//! in the running `velt`, which exports them for it (veltc `build.rs`). Nothing else is linked
//! in: no runtime, no start-up objects, so the library calls the allocator `velt` itself runs on.
//!
//! The linker is the one a debug build of the host uses ([`crate::linker_report`]): the bundled
//! lld, else the system's `cc` (or `$VELT_LINKER`).
//!
//! **Windows** resolves a DLL's imports by name from the modules each import library names, not
//! from the process as a whole: `velt.exe` exports what the library takes (veltc `build.rs`, a
//! module definition file of [`HostExports`]' names), and the link writes an import library of
//! those exports first ([`windows_import_library`]), under the running executable's file name,
//! which the loader matches to the module loaded under that name. The words of the process
//! statics are data, which a DLL reaches only through its import address table: the objects
//! declare them `dllimport` (velt_codegen_llvm `statics.rs`). The DLL exports each object's
//! `velt_hook_*` entry point ([`hook_entries`]), which the loader's `GetProcAddress` finds, and
//! each accessor of a thread-local value the library defines (`velt_tls_get_*`, `velt_tls_set_*`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{LinkerReport, TargetOs};

/// What a hook library takes from the running `velt` on Windows, by name (module docs).
#[derive(Clone, Copy, Debug)]
pub struct HostExports<'a> {
    /// The executable's file name (`velt.exe`): the module the loader resolves the imports in.
    pub exe: &'a str,
    /// Exported data: the words of the process statics.
    pub data: &'a [&'a str],
    /// Exported functions: mimalloc's and the forwards of the hooks std's objects call out to.
    pub functions: &'a [&'a str],
}

/// The file name a hook library has on `os`: the loader of each takes any name, but Windows
/// adds `.dll` to a name without an extension.
pub fn hook_library_extension(os: TargetOs) -> &'static str {
    match os {
        TargetOs::Windows => "dll",
        TargetOs::MacOs | TargetOs::Ios => "dylib",
        TargetOs::Linux => "so",
    }
}

/// Link `objects` (compiled for `target`, the host) into the shared library `out`, which takes
/// `host`'s exports from the running `velt` on Windows (elsewhere the loader finds them by name
/// in the process).
pub fn link_hook_library(
    target: &str,
    objects: &[PathBuf],
    out: &Path,
    host: &HostExports,
) -> Result<(), String> {
    let os =
        TargetOs::from_triple(target).ok_or_else(|| format!("no hook library for `{target}`"))?;
    if matches!(os, TargetOs::Windows) {
        return link_windows(target, objects, out, host);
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

/// The Windows link (module docs): the import library of `host`'s exports, then the DLL, both
/// with the bundled `lld-link` and the kit's libraries, or with the system's `link.exe` and the
/// MSVC libraries.
fn link_windows(
    target: &str,
    objects: &[PathBuf],
    out: &Path,
    host: &HostExports,
) -> Result<(), String> {
    let machine = match crate::kit::Arch::from_triple(target) {
        Some(crate::kit::Arch::X86_64) => "x64",
        Some(crate::kit::Arch::Aarch64) => "arm64",
        None => return Err(format!("no hook library for `{target}`")),
    };
    let (linker, kit) = match crate::linker_report(target)? {
        LinkerReport::Bundled { lld, kit } => {
            let mut cmd = Command::new(lld);
            cmd.args(["-flavor", "link"]);
            (cmd, Some(kit))
        }
        LinkerReport::System { .. } => (crate::system::msvc_linker(target)?, None),
    };
    let rebuilt = || {
        let mut cmd = Command::new(linker.get_program());
        cmd.args(linker.get_args());
        for (k, v) in linker.get_envs() {
            match v {
                Some(v) => cmd.env(k, v),
                None => cmd.env_remove(k),
            };
        }
        cmd
    };
    let import = with_extension(out, "host.lib");
    windows_import_library(rebuilt(), machine, host, &import)?;
    let entries = hook_entries(objects)?;
    let objects = named_objects(objects, out)?;
    let args = dll_args(kit.as_deref(), &objects, &import, &entries, out);
    crate::coff_run::run_coff_linker(rebuilt(), args, out)
}

/// `objects` under names a Windows linker takes as given: both add `.obj` to a file name without
/// an extension, which the build cache's files have. Those get a hard link (or a copy) beside
/// `out`, in the link's own directory.
fn named_objects(objects: &[PathBuf], out: &Path) -> Result<Vec<PathBuf>, String> {
    (objects.iter().enumerate())
        .map(|(i, object)| {
            if object.extension().is_some() {
                return Ok(object.clone());
            }
            let named = with_extension(out, &format!("{i}.obj"));
            std::fs::hard_link(object, &named)
                .or_else(|_| std::fs::copy(object, &named).map(drop))
                .map_err(|e| format!("cannot link {}: {e}", object.display()))?;
            Ok(named)
        })
        .collect()
}

/// `out` with `.<suffix>` added: the link's other files, in the directory of the library.
fn with_extension(out: &Path, suffix: &str) -> PathBuf {
    let mut name = out.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

/// The module definition file of `host`'s exports: the import library made from it names the
/// executable, and each data export is `DATA` (reached through the import address table alone).
fn host_def(host: &HostExports) -> String {
    let mut text = format!("LIBRARY \"{}\"\nEXPORTS\n", host.exe);
    for name in host.data {
        text.push_str(&format!("  {name} DATA\n"));
    }
    for name in host.functions {
        text.push_str(&format!("  {name}\n"));
    }
    text
}

/// Write the import library `out` of `host`'s exports with `cmd` (`lld-link` or `link.exe`, both
/// a librarian after `/lib`).
fn windows_import_library(
    mut cmd: Command,
    machine: &str,
    host: &HostExports,
    out: &Path,
) -> Result<(), String> {
    let def = with_extension(out, "def");
    std::fs::write(&def, host_def(host))
        .map_err(|e| format!("cannot write {}: {e}", def.display()))?;
    cmd.args(["/lib", "/nologo"]);
    cmd.arg(format!("/machine:{machine}"));
    cmd.arg(prefixed("/def:", &def));
    cmd.arg(prefixed("/out:", out));
    crate::run_linker(cmd)
}

fn prefixed(prefix: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(prefix);
    arg.push(path);
    arg
}

/// The DLL's link arguments: with the kit in `kit` (the bundled `lld-link`) its DLL start-up
/// object and import libraries and no default libraries, else (`link.exe`) the MSVC libraries a
/// program's own objects need; the import library `import` of `velt`'s exports; an export of
/// each of `entries`.
fn dll_args(
    kit: Option<&Path>,
    objects: &[PathBuf],
    import: &Path,
    entries: &[String],
    out: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["/NOLOGO", "/DLL", "/INCREMENTAL:NO"]
        .map(OsString::from)
        .into();
    if kit.is_some() {
        args.push("/NODEFAULTLIB".into());
    }
    args.push(prefixed("/OUT:", out));
    if let Some(kit) = kit {
        args.push(prefixed("/LIBPATH:", kit));
        args.push(kit.join("velt_crt_dll.obj").into());
    }
    args.extend(objects.iter().map(OsString::from));
    args.push(import.into());
    match kit {
        Some(_) => args.extend(crate::kit::windows_link_libs().map(OsString::from)),
        None => {
            args.extend((crate::system::windows_hook_library_libs().iter()).map(OsString::from))
        }
    }
    args.extend(
        entries
            .iter()
            .map(|e| OsString::from(format!("/EXPORT:{e}"))),
    );
    args
}

/// The `velt_hook_*` entry points `objects` define, the accessors of thread-local values
/// (`velt_tls_get_*`, `velt_tls_set_*`), and what a library of lasting modules has besides (functions of std,
/// `velt_obj_*`, and words of state), which a Windows DLL exports by name. A file
/// that isn't an object is left to the linker, which says what is wrong with it.
fn hook_entries(objects: &[PathBuf]) -> Result<Vec<String>, String> {
    use object::{Object, ObjectSymbol};
    let mut entries = vec![];
    for path in objects {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let Ok(file) = object::File::parse(&*data) else {
            continue;
        };
        for symbol in file.symbols() {
            let Ok(name) = symbol.name() else { continue };
            let exported = [
                "velt_hook_",
                "velt_tls_get_",
                "velt_tls_set_",
                "velt_obj_",
                "velt_word_",
                "velt_process_",
            ];
            if exported.iter().any(|p| name.starts_with(p))
                && symbol.is_definition()
                && symbol.is_global()
            {
                entries.push(name.to_string());
            }
        }
    }
    entries.sort_unstable();
    entries.dedup();
    Ok(entries)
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

    const HOST: HostExports = HostExports {
        exe: "velt.exe",
        data: &["velt_process_str_epoch"],
        functions: &["mi_malloc", "mi_free"],
    };

    /// The import library names the executable, and a word is data, never a thunk's target.
    #[test]
    fn imports_from_the_running_executable_by_name() {
        assert_eq!(
            host_def(&HOST),
            "LIBRARY \"velt.exe\"\nEXPORTS\n  velt_process_str_epoch DATA\n  mi_malloc\n  mi_free\n"
        );
    }

    #[test]
    fn a_windows_library_links_the_kit_dll_start_and_exports_the_entries() {
        let objects = [PathBuf::from("a.obj")];
        let entries = ["velt_hook_x".to_string()];
        let kit = Path::new("K");
        let a = dll_args(
            Some(kit),
            &objects,
            Path::new("h.host.lib"),
            &entries,
            Path::new("h.dll"),
        );
        let a: Vec<String> = a.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let pos = |s: &str| {
            a.iter()
                .position(|x| x == s)
                .unwrap_or_else(|| panic!("{s} in {a:?}"))
        };
        assert!(pos("/DLL") < pos("/OUT:h.dll"));
        assert!(pos("/NODEFAULTLIB") < pos("a.obj"));
        let crt = kit.join("velt_crt_dll.obj").to_string_lossy().into_owned();
        assert!(pos(&crt) < pos("a.obj") && pos("a.obj") < pos("h.host.lib"));
        assert!(pos("h.host.lib") < pos("ucrt.lib") && pos("kernel32.lib") > pos("a.obj"));
        assert_eq!(a.last().map(String::as_str), Some("/EXPORT:velt_hook_x"));
        // `link.exe`: the MSVC libraries, no kit.
        let system = dll_args(
            None,
            &objects,
            Path::new("h.host.lib"),
            &entries,
            Path::new("h.dll"),
        );
        let system: Vec<String> = (system.iter())
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(system.contains(&"msvcrt.lib".to_string()), "{system:?}");
        assert!(!system
            .iter()
            .any(|a| a == "/NODEFAULTLIB" || a.contains("velt_crt")));
    }

    /// The entries are the objects' defined `velt_hook_*` symbols: not their imports, nor other
    /// functions.
    #[test]
    fn exports_the_defined_entry_points_alone() {
        use object::write::{Object, Symbol, SymbolSection};
        use object::{
            Architecture, BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind,
            SymbolScope,
        };
        let mut obj = Object::new(BinaryFormat::Coff, Architecture::X86_64, Endianness::Little);
        let text = obj.add_section(vec![], b".text".to_vec(), SectionKind::Text);
        obj.append_section_data(text, &[0xc3; 4], 1);
        let mut add = |name: &str, section: SymbolSection, scope: SymbolScope| {
            obj.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: 0,
                size: 0,
                kind: SymbolKind::Text,
                scope,
                weak: false,
                section,
                flags: SymbolFlags::None,
            });
        };
        add(
            "velt_hook_b",
            SymbolSection::Section(text),
            SymbolScope::Linkage,
        );
        add(
            "velt_hook_a",
            SymbolSection::Section(text),
            SymbolScope::Linkage,
        );
        add(
            "velt_hook_imported",
            SymbolSection::Undefined,
            SymbolScope::Linkage,
        );
        add(
            "velt_hook_local",
            SymbolSection::Section(text),
            SymbolScope::Compilation,
        );
        add("helper", SymbolSection::Section(text), SymbolScope::Linkage);
        let dir = std::env::temp_dir().join(format!("velt-hook-entries-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("a.obj");
        std::fs::write(&path, obj.write().expect("object")).expect("write");
        let entries = hook_entries(std::slice::from_ref(&path));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(entries.expect("read"), ["velt_hook_a", "velt_hook_b"]);
    }
}
