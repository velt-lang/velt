//! The shared library `velt dev` loads std's prebuilt hook modules from (veltc
//! `std_cache/prebuilt_jit.rs`): their objects linked once into a library whose undefined
//! symbols (the runtime's `velt_rt_*`, the C library's) the loader resolves in the running
//! `velt`, which exports the runtime's symbols for it (veltc `build.rs`). Nothing else is linked
//! in: no runtime, no start-up objects, so the library calls the runtime and allocator `velt`
//! itself runs on.
//!
//! The linker is the one a debug build of the host uses ([`crate::linker_report`]): the bundled
//! lld, else the system's `cc` (or `$VELT_LINKER`). Windows links no such library yet: `velt.exe`
//! exports nothing, so [`link_hook_library`] says so and `velt dev` compiles the modules in.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{LinkerReport, TargetOs};

/// The file name a hook library has on `os`: the loader of each takes any name, but Windows
/// adds `.dll` to a name without an extension.
pub fn hook_library_extension(os: TargetOs) -> &'static str {
    match os {
        TargetOs::Windows => "dll",
        TargetOs::MacOs => "dylib",
        TargetOs::Linux => "so",
    }
}

/// Link `objects` (compiled for `target`, the host) into the shared library `out`.
pub fn link_hook_library(target: &str, objects: &[PathBuf], out: &Path) -> Result<(), String> {
    let os =
        TargetOs::from_triple(target).ok_or_else(|| format!("no hook library for `{target}`"))?;
    if matches!(os, TargetOs::Windows) {
        return Err("`velt.exe` exports no runtime symbols for a library to call".into());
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

    #[test]
    fn windows_links_none() {
        let e = link_hook_library("x86_64-pc-windows-msvc", &[], Path::new("h.dll"));
        assert!(e.is_err_and(|e| e.contains("exports no runtime symbols")));
    }
}
