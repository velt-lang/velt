//! The system linker: MSVC's `link.exe` (found with `cc::windows_registry::find_tool`, which reads
//! the registry / vswhere and returns the `LIB`/`PATH` environment for the MSVC + Windows SDK
//! libraries, so no "Developer Command Prompt" is needed) or the C compiler driver `cc`, with each
//! platform's native libraries. [`crate::link`] uses it when the bundled linker is not there or
//! `$VELT_LINKER` asks for it.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use crate::{linker_override, native, shared, LinkRequest, TargetOs};

/// How the error starts when there is no MSVC linker (see [`crate::with_bundled_reason`]).
pub(crate) const NO_MSVC_LINKER: &str = "could not find the MSVC linker";

/// Per-platform link settings. Native libraries are what the Rust `std` inside the
/// velt_rt staticlib needs — cross-checked with
/// `cargo rustc -p velt_rt --crate-type staticlib -- --print native-static-libs`.
pub(crate) struct Platform {
    pub(crate) runtime_lib_name: &'static str,
    native_libs: &'static [&'static str],
    /// The native libraries a link against the shared runtime needs: the program's own objects
    /// call the runtime and the C library only; the shared runtime brings its own dependencies.
    shared_native_libs: &'static [&'static str],
    /// Always-on linker arguments.
    base_args: &'static [&'static str],
    debug_args: &'static [&'static str],
    release_args: &'static [&'static str],
}

const WINDOWS: Platform = Platform {
    runtime_lib_name: "velt_support.lib",
    // Rust links the dynamic CRT (/MD) by default on msvc → msvcrt.lib (which pulls in
    // vcruntime.lib + ucrt.lib via /DEFAULTLIB directives).
    native_libs: &[
        "kernel32.lib",
        "advapi32.lib",
        "ntdll.lib",
        "userenv.lib",
        "ws2_32.lib",
        "bcrypt.lib",
        "dbghelp.lib",
        "synchronization.lib",
        "msvcrt.lib",
    ],
    // Besides the C library and kernel32, what std's own `declare c` functions call on Windows
    // (std/lang/hooks/reactor_afd.velt: Winsock, ntdll's AFD calls, `WaitOnAddress`; the time
    // zones std/time/localtime_win32.velt enumerates, advapi32's; bcrypt's random generator): std
    // declares them from `c`, so the program links their import libraries itself. An import library
    // adds nothing a program doesn't call. `shared_libs_tests.rs` checks the list against std.
    shared_native_libs: &[
        "kernel32.lib",
        "advapi32.lib",
        "ws2_32.lib",
        "ntdll.lib",
        "synchronization.lib",
        // The OS random generator (std/lang/random/os_win32.velt's `BCryptGenRandom`).
        "bcrypt.lib",
        "msvcrt.lib",
    ],
    base_args: &[
        "/NOLOGO",
        "/SUBSYSTEM:CONSOLE",
        "/INCREMENTAL:NO",
        crate::WINDOWS_STACK,
        WINDOWS_LOCAL_IMPORTS,
    ],
    debug_args: &["/DEBUG"],
    release_args: &["/OPT:REF", "/OPT:ICF"],
};

const LINUX: Platform = Platform {
    runtime_lib_name: "libvelt_support.a",
    native_libs: &[
        "-lgcc_s",
        "-lutil",
        "-lrt",
        "-lpthread",
        "-lm",
        "-ldl",
        "-lc",
    ],
    shared_native_libs: &["-lm", "-lc"],
    base_args: &["-pie"],
    debug_args: &[],
    release_args: &["-Wl,--gc-sections", "-s"],
};

const MACOS: Platform = Platform {
    runtime_lib_name: "libvelt_support.a",
    // rustc's list minus `-lSystem`: `cc` always links libSystem, and passing it again makes
    // ld64 print "ignoring duplicate libraries" into every link error.
    native_libs: &["-liconv", "-lc", "-lm"],
    // `cc` links libSystem, which has the C library.
    shared_native_libs: &[],
    base_args: &[],
    debug_args: &[],
    release_args: &["-Wl,-dead_strip"],
};

impl Platform {
    /// The native libraries a link of `req` needs: fewer against the shared runtime, which
    /// brings its own (each is a library the linker reads: on macOS the frameworks' stubs took
    /// about 15 ms of a 70 ms debug link, #1135).
    fn libs_for(&self, req: &LinkRequest, os: TargetOs) -> &'static [&'static str] {
        if shared::is_shared(req.runtime_lib, os) {
            self.shared_native_libs
        } else {
            self.native_libs
        }
    }
}

/// Quiets LNK4217, "a locally defined symbol is imported": std's objects import the words of the
/// process statics (`dllimport`, as `velt dev`'s hook library takes them from `velt.exe`), and a
/// program's link defines them, where the linker makes the import address itself.
pub(crate) const WINDOWS_LOCAL_IMPORTS: &str = "/IGNORE:4217";

/// The import libraries a program's link with `link.exe` names (the C library's and the system's).
pub(crate) fn windows_native_libs() -> &'static [&'static str] {
    WINDOWS.native_libs
}

pub(crate) fn platform(os: TargetOs) -> &'static Platform {
    match os {
        TargetOs::Windows => &WINDOWS,
        TargetOs::Linux => &LINUX,
        TargetOs::MacOs => &MACOS,
    }
}

/// The system linker program for `target` (`$VELT_LINKER` as-is, `link.exe` or `cc`).
pub(crate) fn find_system_linker(target: &str) -> Result<PathBuf, String> {
    let os =
        TargetOs::from_triple(target).ok_or_else(|| format!("unsupported target `{target}`"))?;
    let cmd = match os {
        TargetOs::Windows => msvc_linker(target)?,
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
    args.push(req.runtime_lib.into());
    args.extend(
        p.libs_for(req, TargetOs::Windows)
            .iter()
            .map(OsString::from),
    );
    args.extend(shared::helpers_arg(req, TargetOs::Windows));
    Ok(args)
}

pub(crate) fn unix_args(req: &LinkRequest, os: TargetOs) -> Vec<OsString> {
    let p = platform(os);
    let mut args: Vec<OsString> = p.base_args.iter().map(OsString::from).collect();
    if os == TargetOs::MacOs {
        args.extend(["-arch", macos_arch(req.target)].map(OsString::from));
        let requested = std::env::var("MACOSX_DEPLOYMENT_TARGET").ok();
        let version = macos_min_version(req.target, requested.as_deref());
        args.push(format!("-mmacosx-version-min={version}").into());
    }
    let extra = if req.release {
        p.release_args
    } else {
        p.debug_args
    };
    args.extend(extra.iter().map(OsString::from));
    args.extend(req.objects.iter().map(OsString::from));
    args.extend(native::static_objects(req.native));
    if shared::is_shared(req.runtime_lib, os) {
        args.extend(shared::unix_args(req.runtime_lib));
    } else {
        args.push(req.runtime_lib.into());
    }
    args.extend(native::unix_shared_args(req.native));
    let libs = p.libs_for(req, os);
    args.extend(libs.iter().map(OsString::from));
    // The C libraries of `declare c` functions besides (`cc` links libSystem on macOS).
    let covered: Vec<&str> = libs.iter().copied().chain(["-lSystem"]).collect();
    args.extend(native::c_lib_args(req.c_libs, &covered));
    args.extend(shared::helpers_arg(req, os));
    args.push("-o".into());
    args.push(req.output.into());
    args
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
    let version = requested
        .map(str::trim)
        .filter(|v| parse_macos_version(v).is_some_and(|v| v > floor))
        .unwrap_or(floor_text);
    version.to_string()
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
            helpers_lib: None,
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
                helpers_lib: None,
            };
            let os = TargetOs::from_triple(target).unwrap();
            unix_args(&req, os)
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
                helpers_lib: None,
            };
            let a = unix_args(&req, TargetOs::from_triple(target).unwrap());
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
            helpers_lib: None,
        };
        let a: Vec<String> = msvc_args(&req)
            .unwrap()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(a.contains(&"/OUT:out.exe".to_string()));
        assert!(a.contains(&"/DEBUG".to_string()));
        assert!(a.contains(&"msvcrt.lib".to_string()));
        let pos = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert!(
            pos("main.obj") < pos("velt_support.lib")
                && pos("velt_support.lib") < pos("kernel32.lib")
        );

        let req = LinkRequest {
            release: true,
            native: &[],
            c_libs: &[],
            target: "x86_64-unknown-linux-gnu",
            runtime_lib: Path::new("libvelt_support.a"),
            output: Path::new("out"),
            ..req
        };
        let a: Vec<String> = unix_args(&req, TargetOs::Linux)
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&a[a.len() - 2..], &["-o".to_string(), "out".to_string()]);
        assert!(a.contains(&"-lpthread".to_string()) && a.contains(&"-s".to_string()));
    }

    #[test]
    fn a_link_against_the_shared_runtime_names_only_the_c_library() {
        let objs = [PathBuf::from("main.o")];
        let args = |target: &str, rt: &str| -> Vec<String> {
            let req = LinkRequest {
                target,
                objects: &objs,
                runtime_lib: Path::new(rt),
                output: Path::new("out"),
                release: false,
                native: &[],
                c_libs: &[],
                helpers_lib: None,
            };
            let os = TargetOs::from_triple(target).unwrap();
            let a = match os {
                TargetOs::Windows => msvc_args(&req).unwrap(),
                _ => unix_args(&req, os),
            };
            a.iter().map(|s| s.to_string_lossy().into_owned()).collect()
        };
        let mac = args("aarch64-apple-darwin", "/t/libvelt_rt_shared.dylib");
        assert!(mac.contains(&"-lvelt_rt_shared".to_string()));
        assert!(
            !mac.iter().any(|a| a == "-framework" || a == "-liconv"),
            "{mac:?}"
        );
        let mac = args("aarch64-apple-darwin", "/t/libvelt_support.a");
        assert!(mac.contains(&"-liconv".to_string()), "{mac:?}");
        // Frameworks only a package needs are the package's (its bundle's system libraries).
        assert!(!mac.iter().any(|a| a == "-framework"), "{mac:?}");

        let linux = args("x86_64-unknown-linux-gnu", "/t/libvelt_rt_shared.so");
        assert!(linux.contains(&"-lm".to_string()) && linux.contains(&"-lc".to_string()));
        assert!(!linux.contains(&"-lpthread".to_string()), "{linux:?}");
        let linux = args("x86_64-unknown-linux-gnu", "/t/libvelt_support.a");
        assert!(linux.contains(&"-lpthread".to_string()), "{linux:?}");

        let win = args("x86_64-pc-windows-msvc", "C:/t/velt_rt_shared.dll.lib");
        assert!(
            win.contains(&"msvcrt.lib".to_string()) && win.contains(&"kernel32.lib".to_string())
        );
        // std's own C functions (Winsock, AFD, WaitOnAddress, the time zones' advapi32).
        for lib in [
            "advapi32.lib",
            "ws2_32.lib",
            "ntdll.lib",
            "synchronization.lib",
        ] {
            assert!(win.contains(&lib.to_string()), "{win:?}");
        }
        let win = args("x86_64-pc-windows-msvc", "C:/t/velt_support.lib");
        assert!(win.contains(&"ws2_32.lib".to_string()), "{win:?}");
    }

    /// `cc`'s link names the helpers archive (#3315) after the objects, the shared runtime and
    /// the C libraries it names (a program's `fmod` is libm's, not the archive's); not when it
    /// links the static runtime.
    #[test]
    fn the_helpers_archive_follows_the_shared_runtime() {
        let objs = [PathBuf::from("main.o"), PathBuf::from("hook.o")];
        let args = |rt: &str| -> Vec<String> {
            let req = LinkRequest {
                target: "aarch64-unknown-linux-gnu",
                objects: &objs,
                runtime_lib: Path::new(rt),
                output: Path::new("out"),
                release: false,
                native: &[],
                c_libs: &[],
                helpers_lib: Some(Path::new("/t/libvelt_support.a")),
            };
            let a = unix_args(&req, TargetOs::Linux);
            a.iter().map(|s| s.to_string_lossy().into_owned()).collect()
        };
        let pos = |a: &[String], item: &str| a.iter().position(|x| x == item);
        let a = args("/t/libvelt_rt_shared.so");
        let at = pos(&a, "/t/libvelt_support.a").expect("the helpers archive");
        assert!(pos(&a, "hook.o").unwrap() < at, "{a:?}");
        assert!(pos(&a, "-lvelt_rt_shared").unwrap() < at, "{a:?}");
        assert!(pos(&a, "-lm").unwrap() < at, "{a:?}");
        assert!(pos(&a, "-lc").unwrap() < at, "{a:?}");
        let fixed = args("/t/other/libvelt_support.a");
        assert_eq!(pos(&fixed, "/t/libvelt_support.a"), None, "{fixed:?}");
    }

    /// On macOS a link against the shared runtime names no helpers archive: the shared runtime
    /// exports the mimalloc functions the heap hooks call (shared.rs `helpers_arg`).
    #[test]
    fn a_macos_shared_link_takes_mimalloc_from_the_shared_runtime() {
        let objs = [PathBuf::from("main.o")];
        let req = LinkRequest {
            target: "aarch64-apple-darwin",
            objects: &objs,
            runtime_lib: Path::new("/t/libvelt_rt_shared.dylib"),
            output: Path::new("out"),
            release: false,
            native: &[],
            c_libs: &[],
            helpers_lib: Some(Path::new("/t/libvelt_support.a")),
        };
        let a: Vec<String> = (unix_args(&req, TargetOs::MacOs).iter())
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(a.iter().any(|x| x == "-lvelt_rt_shared"), "{a:?}");
        assert!(!a.iter().any(|x| x == "/t/libvelt_support.a"), "{a:?}");
    }
}

#[cfg(test)]
#[path = "shared_libs_tests.rs"]
mod shared_libs_tests;
