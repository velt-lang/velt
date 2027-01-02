//! The compiler of a system that zig has no C library headers for: Xcode's clang for iOS
//! (`xcode.rs`), the NDK's for Android. The archives are zig's `ar` still.

use std::path::Path;
use std::process::Command;

use velt_common::ndk::{self, Ndk};
use velt_common::target::System;

use super::xcode::{self, Xcode};

/// What compiles and links a target's C in zig's place.
pub(super) enum SystemCc {
    Xcode(Xcode),
    Ndk(Ndk),
}

/// Whether `target` is Android.
pub(super) fn is_android(target: &str) -> bool {
    System::of(target) == Some(System::Android)
}

/// Whether the system's own compiler builds a target's libraries, not zig.
pub(super) fn builds(target: &str) -> bool {
    xcode::builds(target) || is_android(target)
}

/// `target` as that compiler takes it.
pub(super) fn target_name(target: &str) -> String {
    match is_android(target) {
        true => ndk::clang_target(target),
        false => xcode::target_name(target),
    }
}

/// The NDK that compiles for `target`. For Android alone: nothing else asks for one.
pub(super) fn ndk(target: &str) -> Result<Option<Ndk>, String> {
    if !is_android(target) {
        return Ok(None);
    }
    let found = Ndk::find();
    let why = |e| format!("its C sources are compiled by Android's NDK for `{target}`: {e}");
    found.map(Some).map_err(why)
}

impl SystemCc {
    /// The one for `target`; `None` for a target that zig compiles for.
    pub(super) fn find(target: &str) -> Result<Option<SystemCc>, String> {
        match ndk(target)? {
            Some(ndk) => Ok(Some(SystemCc::Ndk(ndk))),
            None => Ok(Xcode::find(target)?.map(SystemCc::Xcode)),
        }
    }

    /// What runs `cc <args>`.
    pub(super) fn cc(&self, args: &[String]) -> Command {
        match self {
            SystemCc::Xcode(xcode) => xcode.cc(args),
            SystemCc::Ndk(ndk) => {
                let mut command = Command::new(ndk.program("clang"));
                command.args(args);
                command
            }
        }
    }

    /// The directory with the compiler's own headers, and the system's where they are beside them.
    pub(super) fn headers(&self) -> &Path {
        match self {
            SystemCc::Xcode(xcode) => xcode.headers(),
            SystemCc::Ndk(ndk) => ndk.toolchain(),
        }
    }

    /// What an error calls it.
    pub(super) fn name(&self) -> &'static str {
        match self {
            SystemCc::Xcode(_) => "xcrun clang",
            SystemCc::Ndk(_) => "the NDK's clang",
        }
    }

    /// Whether its linker takes [`super::STRIP`]: Apple's has no such flag any more, and strips
    /// nothing for it.
    pub(super) fn strips(&self) -> bool {
        matches!(self, SystemCc::Ndk(_))
    }
}

/// What a shared library for Android is linked with besides: its parts lie on pages of 16 KB, as
/// devices may have (developer.android.com/guide/practices/page-sizes); NDKs before r28 need telling.
pub(super) const ANDROID_LINK: &str = "-Wl,-z,max-page-size=16384";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_s_own_compiler_is_for_ios_and_android_alone() {
        for (target, name) in [
            ("aarch64-linux-android", "aarch64-linux-android29"),
            ("aarch64-apple-ios-sim", "arm64-apple-ios17.4-simulator"),
        ] {
            assert!(builds(target));
            assert_eq!(target_name(target), name);
        }
        for zig in [
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-musl",
            "x86_64-pc-windows-msvc",
        ] {
            assert!(!builds(zig) && ndk(zig).unwrap().is_none());
            assert!(SystemCc::find(zig).unwrap().is_none(), "{zig}");
        }
    }
}
