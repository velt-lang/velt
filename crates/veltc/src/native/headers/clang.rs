//! The clang that reads a target's C headers: the pinned zig's, which has every system's but Android's,
//! or that of Android's NDK, which has those.

use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::ndk::{self, Ndk};
use velt_common::target::System;
use velt_toolchain::zig;

/// The target as a package's record and messages name it, for reading its C headers; `None` for one
/// without them (WebAssembly).
pub fn header_target(target: &str) -> Option<&'static str> {
    if !is_android(target) {
        return zig::target(target);
    }
    Some(match target.starts_with("aarch64") {
        true => "aarch64-linux-android",
        false => "x86_64-linux-android",
    })
}

fn is_android(target: &str) -> bool {
    System::of(target) == Some(System::Android)
}

/// Whether this machine may have no clang for `target` though headers exist, and has none: no NDK. A
/// program needs one for the constants it takes of headers, not for what its declarations are compared
/// with.
pub(super) fn is_missing(target: &str) -> bool {
    is_android(target) && Ndk::find().is_err()
}

/// Which version of what reads the headers of `target`: another one may say something else of them.
pub(super) fn version(target: &str) -> String {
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
            ("wasm32-wasip1", None),
        ] {
            assert_eq!(header_target(target), name);
        }
        // Nothing but a build for Android asks for an NDK.
        assert_eq!(version("x86_64-unknown-linux-gnu"), zig::VERSION);
        assert!(!is_missing("x86_64-unknown-linux-gnu"));
    }
}
