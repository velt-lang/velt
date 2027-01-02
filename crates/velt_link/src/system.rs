//! The system linker: MSVC's `link.exe` (found with `cc::windows_registry::find_tool`, which reads
//! the registry / vswhere and returns the `LIB`/`PATH` environment for the MSVC + Windows SDK
//! libraries, so no "Developer Command Prompt" is needed) or the C compiler driver `cc`, with each
//! platform's native libraries. [`crate::link`] uses it when the bundled linker is not there or
//! `$VELT_LINKER` asks for it.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use crate::{ios, linker_override, native, LinkRequest, TargetOs};

/// How the error starts when there is no MSVC linker (see [`crate::with_bundled_reason`]).
pub(crate) const NO_MSVC_LINKER: &str = "could not find the MSVC linker";

/// Per-platform link settings.
pub(crate) struct Platform {
    pub(crate) runtime_lib_name: &'static str,
    /// The system's libraries std calls (each is one the linker reads: on macOS the frameworks'
    /// stubs took about 15 ms of a 70 ms debug link, #1135).
    native_libs: &'static [&'static str],
    /// Always-on linker arguments.
    base_args: &'static [&'static str],
    debug_args: &'static [&'static str],
    release_args: &'static [&'static str],
}

const WINDOWS: Platform = Platform {
    runtime_lib_name: "velt_support.lib",
    // Besides the C library and kernel32, what std's own `declare c` functions call on Windows
    // (std/lang/hooks/reactor_afd.velt: Winsock, ntdll's AFD calls, `WaitOnAddress`; the time
    // zones std/time/localtime_win32.velt enumerates, advapi32's; bcrypt's random generator): std
    // declares them from `c`, so the program links their import libraries itself. An import library
    // adds nothing a program doesn't call. `shared_libs_tests.rs` checks the list against std.
    native_libs: &[
        "kernel32.lib",
        "advapi32.lib",
        "ws2_32.lib",
        "ntdll.lib",
        "synchronization.lib",
        // The OS random generator (std/lang/random/os_win32.velt's `BCryptGenRandom`).
        "bcrypt.lib",
        // The dynamic CRT (its directives bring vcruntime.lib and ucrt.lib).
        "msvcrt.lib",
    ],
    base_args: &[
        "/NOLOGO",
        "/SUBSYSTEM:CONSOLE",
        "/INCREMENTAL:NO",
        crate::WINDOWS_STACK,
    ],
    // A debug build drops what nothing calls too: std's prebuilt objects define far more functions
    // than a program calls (velt_common `std_hooks/prebuilt.rs`). It folds no identical functions,
    // which `/OPT:REF` brings along: the cycle collector tells types apart by the addresses of
    // their trace glue (velt_vir `glue/cycle_desc.rs`).
    debug_args: &["/DEBUG", crate::WINDOWS_PDB_NAME, "/OPT:REF", "/OPT:NOICF"],
    release_args: &["/OPT:REF", "/OPT:ICF"],
};

const LINUX: Platform = Platform {
    runtime_lib_name: "libvelt_support.a",
    // As needed (`unix_args`): a program that calls nothing of libm's doesn't load it. The
    // unwinder (`libgcc_s`) is linked statically ([`LINUX_UNWINDER`]).
    native_libs: &["-lutil", "-lrt", "-lpthread", "-lm", "-ldl", "-lc"],
    base_args: &["-pie"],
    debug_args: &["-Wl,--gc-sections"],
    release_args: &["-Wl,--gc-sections", "-s"],
};

/// `cc`'s flag linking gcc's unwinder (`libgcc_eh.a`) into the program in place of
/// `libgcc_s.so.1`.
const LINUX_UNWINDER: &str = "-static-libgcc";

const MACOS: Platform = Platform {
    runtime_lib_name: "libvelt_support.a",
    // `cc` links libSystem, which has the C library.
    native_libs: &[],
    base_args: &[],
    debug_args: &["-Wl,-dead_strip"],
    release_args: &["-Wl,-dead_strip"],
};

/// The import libraries of a Windows hook library linked by `link.exe` (velt_link
/// `hook_library.rs`): std's objects call the C library and the system DLLs std declares, as a
/// program's own objects do.
pub(crate) fn windows_hook_library_libs() -> &'static [&'static str] {
    WINDOWS.native_libs
}

pub(crate) fn platform(os: TargetOs) -> &'static Platform {
    match os {
        TargetOs::Windows => &WINDOWS,
        TargetOs::Linux => &LINUX,
        // Xcode's clang links libSystem for both.
        TargetOs::MacOs | TargetOs::Ios => &MACOS,
    }
}

/// The system linker program for `target` (`$VELT_LINKER` as-is, `link.exe` or `cc`).
pub(crate) fn find_system_linker(target: &str) -> Result<PathBuf, String> {
    let os =
        TargetOs::from_triple(target).ok_or_else(|| format!("unsupported target `{target}`"))?;
    let cmd = match os {
        TargetOs::Windows => msvc_linker(target)?,
        TargetOs::Ios => {
            crate::refuse_link_here(target)?;
            ios::linker(target)
        }
        TargetOs::Linux | TargetOs::MacOs => {
            let cmd = unix_linker();
            if linker_override().is_none()
                && !Command::new(cmd.get_program())
                    .arg("--version")
                    .output()
                    .is_ok_and(|o| o.status.success())
            {
                return Err("could not run the system C compiler `cc`, which Velt uses as the linker. Install it (Debian/Ubuntu: `sudo apt install build-essential`; Fedora: `sudo dnf install gcc`; macOS: `xcode-select --install`), or set $VELT_LINKER"
                    .into());
            }
            cmd
        }
    };
    Ok(PathBuf::from(cmd.get_program()))
}

pub(crate) fn msvc_args(req: &LinkRequest) -> Result<Vec<OsString>, String> {
    let p = &WINDOWS;
    let mut args: Vec<OsString> = p.base_args.iter().map(OsString::from).collect();
    let extra = if req.release {
        p.release_args
    } else {
        p.debug_args
    };
    args.extend(extra.iter().map(OsString::from));
    let mut out = OsString::from("/OUT:");
    out.push(req.output);
    args.push(out);
    args.extend(req.objects.iter().map(OsString::from));
    args.extend(native::msvc_args(req.native)?);
    args.extend(native::c_lib_args(req.c_libs, &[]));
    args.extend(p.native_libs.iter().map(OsString::from));
    args.push(req.runtime_lib.into());
    Ok(args)
}

pub(crate) fn unix_args(req: &LinkRequest, os: TargetOs) -> Result<Vec<OsString>, String> {
    let p = platform(os);
    let mut args: Vec<OsString> = match req.library {
        Some(_) => crate::library::cc_args(req)?,
        None => p.base_args.iter().map(OsString::from).collect(),
    };
    if os == TargetOs::MacOs {
        args.extend(["-arch", macos_arch(req.target)].map(OsString::from));
        let requested = std::env::var("MACOSX_DEPLOYMENT_TARGET").ok();
        let version = macos_min_version(req.target, requested.as_deref());
        args.push(format!("-mmacosx-version-min={version}").into());
    }
    if os == TargetOs::Ios {
        args.extend(ios::target_args(req.target));
    }
    let extra = if req.release {
        p.release_args
    } else {
        p.debug_args
    };
    args.extend(extra.iter().map(OsString::from));
    args.extend(req.objects.iter().map(OsString::from));
    args.extend(native::static_objects(req.native));
    let libs = p.native_libs;
    let linux = os == TargetOs::Linux;
    if linux && native::records_all(req.native) {
        // Some distributions' `cc` starts with `--as-needed`. Each is recorded, before the C library, as the bundled lld does: one that only another of
        // them calls too. The loader takes a name of the first that has it, as a static link does.
        args.push("-Wl,--no-as-needed".into());
    }
    args.extend(native::unix_shared_args(req.native));
    if linux {
        // The unwinder in the program, not `libgcc_s.so.1` (about 100 KB of a program's resident
        // memory and one more library to load), unless a package's shared library is linked:
        // an exception crossing it and the program's frames then has one unwinder.
        let shared = native::records_all(req.native);
        args.push(if shared { "-lgcc_s" } else { LINUX_UNWINDER }.into());
        if shared && !req.c_libs.is_empty() {
            args.extend(native::c_lib_args(req.c_libs, &[]));
        }
        args.push("-Wl,--as-needed".into());
    }
    args.extend(libs.iter().map(OsString::from));
    // The C libraries of `declare c` functions besides (`cc` links libSystem on macOS).
    let covered: Vec<&str> = libs.iter().copied().chain(["-lSystem"]).collect();
    args.extend(native::c_lib_args(req.c_libs, &covered));
    args.push(req.runtime_lib.into());
    if linux {
        // Again after the runtime's archive: GNU ld records a library linked as needed only for
        // what the objects before it call.
        args.extend(libs.iter().map(OsString::from));
        args.push("-Wl,--no-as-needed".into());
    }
    args.push("-o".into());
    args.push(req.output.into());
    Ok(args)
}

/// `cc` on macOS is a universal driver that links for the architecture the *calling process*
/// runs as, so an arm64 `velt` would link x86_64 objects as arm64 (and fail) without this.
pub(crate) fn macos_arch(target: &str) -> &'static str {
    if target.starts_with("x86_64") {
        "x86_64"
    } else {
        "arm64"
    }
}

/// Oldest macOS the executable runs on: `$MACOSX_DEPLOYMENT_TARGET` (as for rustc and clang),
/// raised to the runtime's minimum, else that minimum. Without the flag `cc` stamps the build
/// machine's OS version into `LC_BUILD_VERSION`, and programs refuse to start on older systems.
/// The minimums are rustc's (so the runtime library's) and the Cranelift objects': 11.0 on
/// arm64, 10.12 on x86_64. An unparsable value is ignored, like a missing one.
pub(crate) fn macos_min_version(target: &str, requested: Option<&str>) -> String {
    let (floor, floor_text) = if target.starts_with("x86_64") {
        ((10, 12, 0), "10.12")
    } else {
        ((11, 0, 0), "11.0")
    };
    newer_version(requested, floor)
        .unwrap_or(floor_text)
        .to_string()
}

/// `requested`, a deployment target of the environment, where it is a version above `floor`.
pub(crate) fn newer_version(requested: Option<&str>, floor: (u32, u32, u32)) -> Option<&str> {
    requested
        .map(str::trim)
        .filter(|v| parse_macos_version(v).is_some_and(|v| v > floor))
}

/// `major[.minor[.patch]]`.
fn parse_macos_version(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split('.');
    let mut next = || parts.next().map(str::parse::<u32>).transpose().ok();
    let version = (next()??, next()?.unwrap_or(0), next()?.unwrap_or(0));
    parts.next().is_none().then_some(version)
}

pub(crate) fn unix_linker() -> Command {
    linker_override().unwrap_or_else(|| Command::new("cc"))
}

#[cfg(windows)]
pub(crate) fn msvc_linker(target: &str) -> Result<Command, String> {
    if let Some(cmd) = linker_override() {
        return Ok(cmd);
    }
    // `find_tool` wants an MSVC target triple; normalize e.g. `x86_64-windows` spellings.
    let arch = target.split('-').next().unwrap_or("x86_64");
    let triple = format!("{arch}-pc-windows-msvc");
    let tool = cc::windows_registry::find_tool(&triple, "link.exe").ok_or_else(|| {
        format!(
            "{NO_MSVC_LINKER} (link.exe). Install Visual Studio or the \"Build Tools for Visual \
             Studio\" with the \"Desktop development with C++\" workload (MSVC + Windows SDK), or \
             set $VELT_LINKER to link.exe"
        )
    })?;
    // `to_command` applies the LIB / PATH / INCLUDE environment that find_tool discovered.
    Ok(tool.to_command())
}

#[cfg(not(windows))]
pub(crate) fn msvc_linker(_target: &str) -> Result<Command, String> {
    Err("linking for Windows requires a Windows host".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn windows_main_thread_gets_the_stack_of_the_other_platforms() {
        let req = LinkRequest {
            target: "x86_64-pc-windows-msvc",
            objects: &[],
            runtime_lib: Path::new("velt_support.lib"),
            output: Path::new("out.exe"),
            release: true,
            native: &[],
            c_libs: &[],
            library: None,
        };
        let args = msvc_args(&req).unwrap();
        assert!(args.iter().any(|a| a == "/STACK:8388608"), "{args:?}");
    }

    #[test]
    fn macos_links_for_the_oldest_supported_version() {
        let args = |target| {
            let req = LinkRequest {
                target,
                objects: &[],
                runtime_lib: Path::new("rt"),
                output: Path::new("out"),
                release: false,
                native: &[],
                c_libs: &[],
                library: None,
            };
            let os = TargetOs::from_triple(target).unwrap();
            unix_args(&req, os).unwrap()
        };
        let min = |target| {
            args(target)
                .into_iter()
                .find(|a| a.to_string_lossy().starts_with("-mmacosx-version-min="))
        };
        assert_eq!(
            min("aarch64-apple-darwin"),
            Some("-mmacosx-version-min=11.0".into())
        );
        assert_eq!(
            min("x86_64-apple-darwin"),
            Some("-mmacosx-version-min=10.12".into())
        );
        assert_eq!(min("aarch64-unknown-linux-gnu"), None);
    }

    #[test]
    fn macos_deployment_target_is_honored_above_the_minimum() {
        let min = |t, r| format!("-mmacosx-version-min={}", macos_min_version(t, r));
        assert_eq!(
            min("aarch64-apple-darwin", Some("13.4")),
            "-mmacosx-version-min=13.4"
        );
        assert_eq!(
            min("x86_64-apple-darwin", Some("10.15")),
            "-mmacosx-version-min=10.15"
        );
        // Older than the runtime supports, or not a version: the runtime's minimum.
        assert_eq!(
            min("aarch64-apple-darwin", Some("10.15")),
            "-mmacosx-version-min=11.0"
        );
        assert_eq!(
            min("x86_64-apple-darwin", Some("10.9")),
            "-mmacosx-version-min=10.12"
        );
        assert_eq!(
            min("aarch64-apple-darwin", Some("latest")),
            "-mmacosx-version-min=11.0"
        );
        assert_eq!(
            min("aarch64-apple-darwin", Some("")),
            "-mmacosx-version-min=11.0"
        );
        assert_eq!(parse_macos_version("12"), Some((12, 0, 0)));
        assert_eq!(parse_macos_version("12.3.1"), Some((12, 3, 1)));
        assert_eq!(parse_macos_version("12.3.1.4"), None);
        assert_eq!(parse_macos_version("12."), None);
    }

    #[test]
    fn macos_links_for_the_target_arch() {
        let arch = |target| {
            let req = LinkRequest {
                target,
                objects: &[],
                runtime_lib: Path::new("rt"),
                output: Path::new("out"),
                release: false,
                native: &[],
                c_libs: &[],
                library: None,
            };
            let a = unix_args(&req, TargetOs::from_triple(target).unwrap()).unwrap();
            let i = a.iter().position(|s| s == "-arch")?;
            Some(a[i + 1].to_string_lossy().into_owned())
        };
        assert_eq!(arch("x86_64-apple-darwin").as_deref(), Some("x86_64"));
        assert_eq!(arch("aarch64-apple-darwin").as_deref(), Some("arm64"));
        assert_eq!(arch("arm64-apple-macosx11.0").as_deref(), Some("arm64"));
        assert_eq!(arch("aarch64-unknown-linux-gnu"), None);
    }

    #[test]
    fn arg_lists() {
        let objs = [PathBuf::from("main.obj")];
        let req = LinkRequest {
            target: "x86_64-pc-windows-msvc",
            objects: &objs,
            runtime_lib: Path::new("velt_support.lib"),
            output: Path::new("out.exe"),
            release: false,
            native: &[],
            c_libs: &[],
            library: None,
        };
        let a: Vec<String> = msvc_args(&req)
            .unwrap()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(a.contains(&"/OUT:out.exe".to_string()));
        assert!(a.contains(&"/DEBUG".to_string()) && a.contains(&"/OPT:NOICF".to_string()));
        assert!(a.contains(&crate::WINDOWS_PDB_NAME.to_string()));
        assert!(a.contains(&"msvcrt.lib".to_string()));
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert!(
            pos("main.obj") < pos("velt_support.lib")
                && pos("kernel32.lib") < pos("velt_support.lib")
        );

        let req = LinkRequest {
            release: true,
            native: &[],
            c_libs: &[],
            library: None,
            target: "x86_64-unknown-linux-gnu",
            runtime_lib: Path::new("libvelt_support.a"),
            output: Path::new("out"),
            ..req
        };
        let a: Vec<String> = unix_args(&req, TargetOs::Linux)
            .unwrap()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&a[a.len() - 2..], &["-o".to_string(), "out".to_string()]);
        assert!(a.contains(&"-lpthread".to_string()) && a.contains(&"-s".to_string()));
        // The C libraries as needed, also after the runtime's archive; the unwinder static.
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        let last = |s: &str| a.iter().rposition(|x| x == s).unwrap();
        assert!(pos("-Wl,--as-needed") < pos("-lm") && pos("-lm") < pos("libvelt_support.a"));
        assert!(pos("libvelt_support.a") < last("-lm") && last("-lm") < pos("-Wl,--no-as-needed"));
        assert!(a.contains(&"-static-libgcc".to_string()) && !a.contains(&"-lgcc_s".to_string()));
    }
}

#[cfg(test)]
#[path = "shared_libs_tests.rs"]
mod shared_libs_tests;
