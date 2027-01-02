//! The clang that reads a target's C headers: the pinned zig's, which has every system's but the phones',
//! that of Android's NDK or, on a Mac, Xcode's for iOS, which have those.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use velt_common::ndk::{self, Ndk};
use velt_common::target::{self, System};
use velt_toolchain::zig;

/// The target as a package's record and messages name it, for reading its C headers; `None` for one
/// without them (WebAssembly).
pub fn header_target(target: &str) -> Option<&'static str> {
    Some(match System::of(target) {
        Some(System::Android) if target.starts_with("aarch64") => "aarch64-linux-android",
        Some(System::Android) => "x86_64-linux-android",
        Some(System::Ios { simulator: true }) => "aarch64-apple-ios-sim",
        Some(System::Ios { simulator: false }) => "aarch64-apple-ios",
        _ => return zig::target(target),
    })
}

/// The SDK of Xcode's with the headers of `target`, for iOS.
fn ios_sdk(target: &str) -> Option<&'static str> {
    match System::of(target) {
        Some(System::Ios { simulator: true }) => Some("iphonesimulator"),
        Some(System::Ios { simulator: false }) => Some("iphoneos"),
        _ => None,
    }
}

/// The version of Xcode's SDK `sdk`; `None` where there is no Xcode. Asked once.
fn sdk_version(sdk: &str) -> Option<String> {
    static ASKED: [OnceLock<Option<String>>; 2] = [const { OnceLock::new() }; 2];
    let asked = &ASKED[usize::from(sdk == "iphoneos")];
    let ask = || {
        let mut xcrun = Command::new("xcrun");
        let out = xcrun.args(["--sdk", sdk, "--show-sdk-version"]).output();
        let out = out.ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    asked.get_or_init(ask).clone()
}

fn is_android(target: &str) -> bool {
    System::of(target) == Some(System::Android)
}

/// Whether the system's own compiler reads the headers of `target`, not zig.
pub(super) fn of_system(target: &str) -> bool {
    is_android(target) || ios_sdk(target).is_some()
}

/// Whether this machine may have no clang for `target` though headers exist, and has none: no NDK, no Xcode. A
/// program needs one for the constants it takes of headers, not for what its declarations are compared
/// with.
pub fn is_missing(target: &str) -> bool {
    match ios_sdk(target) {
        Some(sdk) => sdk_version(sdk).is_none(),
        None => is_android(target) && Ndk::find().is_err(),
    }
}

/// The machine that reads the headers of the phone's system `target`.
pub fn machine(target: &str) -> &'static str {
    match is_android(target) {
        true => "a machine with Android's NDK",
        false => "a Mac with Xcode",
    }
}

/// Which version of what reads the headers of `target`: another one may say something else of them.
pub(super) fn version(target: &str) -> String {
    if let Some(sdk) = ios_sdk(target) {
        return format!("{sdk} {}", sdk_version(sdk).unwrap_or_default());
    }
    match is_android(target) {
        true => Ndk::find().map_or_else(|_| String::new(), |ndk| format!("ndk {}", ndk.revision)),
        false => zig::VERSION.to_string(),
    }
}

/// A clang for one target.
pub(super) struct Clang {
    program: PathBuf,
    /// The target as it takes it.
    pub(super) target: String,
    /// What comes before clang's own arguments: `zig cc` compiles, `zig clang` is clang itself.
    cc: &'static [&'static str],
    clang: &'static [&'static str],
}

impl Clang {
    /// The one that reads the headers of `target` (as Velt or [`header_target`] names it), with Velt's home
    /// at `home`, where zig is installed.
    pub(super) fn find(home: &Path, target: &str) -> Result<Clang, String> {
        if is_android(target) {
            let why = |e| format!("Android's NDK has the headers of `{target}`: {e}");
            return Ok(Clang {
                program: Ndk::find().map_err(why)?.program("clang"),
                target: ndk::clang_target(target),
                cc: &[],
                clang: &[],
            });
        }
        if let Some(sdk) = ios_sdk(target) {
            if sdk_version(sdk).is_none() {
                return Err(format!(
                    "Xcode has the headers of `{target}`, and `xcrun --sdk {sdk}` finds none: build it \
                     on a Mac with Xcode"
                ));
            }
            let args: &'static [&'static str] = match sdk {
                "iphoneos" => &["--sdk", "iphoneos", "clang"],
                _ => &["--sdk", "iphonesimulator", "clang"],
            };
            return Ok(Clang {
                program: "xcrun".into(),
                target: target::clang_triple(target, &target::ios_oldest()),
                cc: args,
                clang: args,
            });
        }
        // Already zig's name for a target of a record.
        let name = zig::target(target).unwrap_or(target);
        Ok(Clang {
            program: zig::zig(home)?,
            target: name.to_string(),
            cc: &["cc"],
            clang: &["clang"],
        })
    }

    /// It, run in `dir` (with zig's caches there), as a compiler.
    pub(super) fn cc(&self, dir: &Path) -> Command {
        self.command(dir, self.cc)
    }

    /// It, run in `dir`, to be given clang's own arguments (`-cc1` first).
    pub(super) fn cc1(&self, dir: &Path) -> Command {
        self.command(dir, self.clang)
    }

    fn command(&self, dir: &Path, first: &[&str]) -> Command {
        let dir = vpm::relpath::plain(dir);
        let cache = dir.join("zig-cache");
        let mut c = Command::new(&self.program);
        c.current_dir(&dir)
            .env("ZIG_GLOBAL_CACHE_DIR", &cache)
            .env("ZIG_LOCAL_CACHE_DIR", &cache)
            .args(first);
        c
    }

    /// Why it did not run.
    pub(super) fn failed(&self, e: &std::io::Error) -> String {
        format!("running {}: {e}", self.program.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_s_headers_are_zig_s_or_the_ndk_s() {
        for (target, name) in [
            ("x86_64-pc-windows-msvc", Some("x86_64-windows-gnu")),
            ("aarch64-apple-darwin", Some("aarch64-macos")),
            ("aarch64-linux-android", Some("aarch64-linux-android")),
            ("x86_64-linux-android", Some("x86_64-linux-android")),
            ("aarch64-apple-ios-sim", Some("aarch64-apple-ios-sim")),
            ("aarch64-apple-ios", Some("aarch64-apple-ios")),
            ("wasm32-wasip1", None),
        ] {
            assert_eq!(header_target(target), name);
        }
        // Nothing but a build for Android asks for an NDK.
        assert_eq!(version("x86_64-unknown-linux-gnu"), zig::VERSION);
        assert!(!is_missing("x86_64-unknown-linux-gnu"));
    }
}
