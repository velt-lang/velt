//! The pinned zig toolchain (docs/internals/design/c-ffi.md "Checking declarations against C
//! headers", "Where libraries come from"): its clang parses C headers for every target, with
//! zig's own libc headers, so a package author's build can check `declare c` functions against
//! them, and `zig cc` builds a package's C `sources` for every target from one machine. Its clang
//! also compiles native release builds' IR (`velt_codegen_llvm::clang_zig`, #4195). `velt`
//! downloads it on first use into `$VELT_HOME/cache/zig/<version>/`, verified against its pinned
//! checksum (`packages/vpm/src/toolchain/zig.velt`); `$VELT_ZIG` names a zig of the same version to
//! use instead (offline machines, CI). Users installing a published package never run it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::cli::Cli;

/// The zig release whose clang checks headers and builds C sources. A new one changes
/// `ZIG_VERSION` and the checksums in `zig.velt` too.
pub const VERSION: &str = "0.17.1";

/// The LLVM version [`VERSION`]'s clang reports (`zig clang --version`). Release builds compile
/// with a system clang that reports exactly this version, else with zig's clang
/// (`velt_codegen_llvm::clang_zig`), so a zig bump changes this too.
pub const LLVM_VERSION: &str = "22.1.8";

/// This machine as zig names hosts (`aarch64-macos`); `None` on one zig has no release for.
fn host() -> Option<&'static str> {
    host_of(machine(), std::env::consts::OS)
}

/// The processor of this machine. Not always the one `velt` was built for: an arm64 Windows runs the
/// x86_64 `velt` under emulation, and an emulated zig there stood still at its start now and then
/// (#7396). `packages/vpm/src/toolchain/zig.velt`, which puts zig where this looks, asks the same.
#[cfg(windows)]
fn machine() -> &'static str {
    use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
    let (mut process, mut native) = (0, 0);
    // SAFETY: this process's own handle, and two words of ours to fill.
    let asked = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) };
    if asked != 0 && native == IMAGE_FILE_MACHINE_ARM64 {
        return "aarch64";
    }
    std::env::consts::ARCH
}

#[cfg(not(windows))]
fn machine() -> &'static str {
    std::env::consts::ARCH
}

fn host_of(arch: &str, os: &str) -> Option<&'static str> {
    let host = match (arch, os) {
        ("aarch64", "macos") => "aarch64-macos",
        ("x86_64", "macos") => "x86_64-macos",
        ("x86_64", "linux") => "x86_64-linux",
        ("aarch64", "linux") => "aarch64-linux",
        ("x86_64", "windows") => "x86_64-windows",
        ("aarch64", "windows") => "aarch64-windows",
        _ => return None,
    };
    Some(host)
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "zig.exe"
    } else {
        "zig"
    }
}

/// The zig executable to run: `$VELT_ZIG`, or the pinned release in `home`'s cache, which `velt`
/// downloads first if it isn't there. `Err` says why there is none.
pub fn zig(home: &Path) -> Result<PathBuf, String> {
    if let Some(path) = named() {
        return check_version(path);
    }
    if let Some(exe) = cached(home) {
        return Ok(exe);
    }
    let cli = Cli::needed(&format!("downloading zig {VERSION}"))
        .map_err(|e| format!("{e}; or set VELT_ZIG to a zig {VERSION}"))?;
    let args = [OsStr::new("zig"), OsStr::new(VERSION)];
    cli.ask(&args, None, &[("VELT_HOME", home.as_os_str())])?;
    cached(home).ok_or_else(|| {
        format!(
            "`{}` did not put zig {VERSION} in `{}`",
            cli.path().display(),
            cache_dir(home).display()
        )
    })
}

/// The zig to run if there is one without downloading: `$VELT_ZIG` (of the pinned version), or
/// the pinned release already in `home`'s cache.
pub fn installed(home: &Path) -> Option<PathBuf> {
    if let Some(path) = named() {
        return check_version(path).ok();
    }
    cached(home)
}

/// `$VELT_ZIG`; empty is as unset, as `velt` reads it.
fn named() -> Option<PathBuf> {
    let path = std::env::var_os("VELT_ZIG").filter(|z| !z.is_empty())?;
    Some(PathBuf::from(path))
}

/// The pinned release in `home`'s cache, if it is there.
fn cached(home: &Path) -> Option<PathBuf> {
    let exe = cache_dir(home)
        .join(format!("zig-{}-{VERSION}", host()?))
        .join(exe_name());
    exe.is_file().then_some(exe)
}

/// Where the pinned release is kept in `home`.
fn cache_dir(home: &Path) -> PathBuf {
    home.join("cache").join("zig").join(VERSION)
}

/// The target as zig names it, for reading its C headers; `None` for one without them
/// (WebAssembly). Windows targets read zig's MinGW headers, which have the MSVC targets' type
/// sizes.
pub fn target(triple: &str) -> Option<&'static str> {
    Some(match triple {
        "aarch64-apple-darwin" => "aarch64-macos",
        "x86_64-apple-darwin" => "x86_64-macos",
        "x86_64-unknown-linux-gnu" => "x86_64-linux-gnu",
        "aarch64-unknown-linux-gnu" => "aarch64-linux-gnu",
        "x86_64-unknown-linux-musl" => "x86_64-linux-musl",
        "aarch64-unknown-linux-musl" => "aarch64-linux-musl",
        t if t.starts_with("x86_64-pc-windows") => "x86_64-windows-gnu",
        t if t.starts_with("aarch64-pc-windows") => "aarch64-windows-gnu",
        _ => return None,
    })
}

/// The target as zig names it, for building C sources: [`target`], with the oldest system the
/// runtime supports where the name says one, so a library neither raises what a program needs nor
/// depends on the machine it was built on. `None` for one without a C library (WebAssembly).
pub fn build_target(triple: &str) -> Option<&'static str> {
    Some(match triple {
        "aarch64-apple-darwin" => "aarch64-macos.11.0",
        "x86_64-apple-darwin" => "x86_64-macos.10.12",
        "x86_64-unknown-linux-gnu" => "x86_64-linux-gnu.2.17",
        "aarch64-unknown-linux-gnu" => "aarch64-linux-gnu.2.17",
        _ => return target(triple),
    })
}

/// `path` if it is a zig of [`VERSION`].
fn check_version(path: PathBuf) -> Result<PathBuf, String> {
    let out = std::process::Command::new(&path)
        .arg("version")
        .output()
        .map_err(|e| format!("VELT_ZIG={}: {e}", path.display()))?;
    if !out.status.success() {
        return Err(format!(
            "VELT_ZIG={}: `zig version` failed ({}): {}",
            path.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if version != VERSION {
        return Err(format!(
            "VELT_ZIG={} is zig {version}, not the pinned zig {VERSION}",
            path.display()
        ));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every machine but an arm64 Windows gets the zig of what `velt` was built for.
    #[test]
    fn a_machine_gets_the_zig_of_its_own_processor() {
        for (arch, os, zig) in [
            ("aarch64", "macos", "aarch64-macos"),
            ("x86_64", "macos", "x86_64-macos"),
            ("x86_64", "linux", "x86_64-linux"),
            ("aarch64", "linux", "aarch64-linux"),
            ("x86_64", "windows", "x86_64-windows"),
            ("aarch64", "windows", "aarch64-windows"),
        ] {
            assert_eq!(host_of(arch, os), Some(zig));
        }
        assert_eq!(host_of("riscv64", "linux"), None);
        if !cfg!(windows) || cfg!(target_arch = "aarch64") {
            assert_eq!(machine(), std::env::consts::ARCH);
        }
        // What Windows says of the machine to every process of it, emulated or not.
        #[cfg(windows)]
        {
            let key = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
            let out = std::process::Command::new("reg")
                .args(["query", key, "/v", "PROCESSOR_ARCHITECTURE"])
                .output()
                .unwrap();
            let arm = String::from_utf8_lossy(&out.stdout).contains("ARM64");
            assert_eq!(machine() == "aarch64", arm, "{out:?}");
        }
    }

    #[test]
    fn build_targets_name_the_oldest_system_the_runtime_supports() {
        assert_eq!(
            build_target("aarch64-apple-darwin"),
            Some("aarch64-macos.11.0")
        );
        assert_eq!(
            build_target("x86_64-apple-darwin"),
            Some("x86_64-macos.10.12")
        );
        assert_eq!(
            build_target("x86_64-unknown-linux-gnu"),
            Some("x86_64-linux-gnu.2.17")
        );
        assert_eq!(
            build_target("x86_64-unknown-linux-musl"),
            Some("x86_64-linux-musl")
        );
        assert_eq!(
            build_target("x86_64-pc-windows-msvc"),
            Some("x86_64-windows-gnu")
        );
        assert_eq!(build_target("wasm32-wasip1"), None);
    }

    /// A zig that can't run says why, not "is zig ``" with an empty version.
    #[cfg(unix)]
    #[test]
    fn a_zig_that_fails_to_run_says_why() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("zig");
        std::fs::write(&path, "#!/bin/sh\necho no loader >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = check_version(path).unwrap_err();
        assert!(
            e.contains("`zig version` failed") && e.contains("no loader"),
            "{e}"
        );
    }
}
