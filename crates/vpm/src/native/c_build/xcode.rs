//! C and Objective-C sources for iOS: compiled and linked by Xcode's clang against its SDK, on a
//! Mac. zig has no C library headers for iOS, and a program for it is linked by Xcode anyway
//! (velt_link `ios.rs`). The archive is zig's `ar` still, as for macOS.

use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::target::{self, System};

use super::apple_sdk;

/// Xcode's clang for a target.
pub(super) struct Xcode {
    /// The SDK's name, as `xcrun` takes it.
    sdk: &'static str,
    /// clang itself, inside its toolchain.
    clang: PathBuf,
}

/// Whether Xcode builds a target's libraries.
pub(super) fn builds(target: &str) -> bool {
    matches!(System::of(target), Some(System::Ios { .. }))
}

/// `target` as Xcode's clang takes it.
pub(super) fn target_name(target: &str) -> String {
    target::clang_triple(target, &target::ios_oldest())
}

impl Xcode {
    /// The clang `xcrun` finds for `target`; `None` for a target that zig compiles for.
    pub(super) fn find(target: &str) -> Result<Option<Xcode>, String> {
        if !builds(target) {
            return Ok(None);
        }
        let sdk = apple_sdk::name(target);
        let found = apple_sdk::xcrun(sdk, &["--find", "clang"]).ok_or_else(|| {
            format!(
                "its C sources are compiled by Xcode for `{target}`, and `xcrun --sdk {sdk} --find \
                 clang` finds none: build it on a Mac with Xcode"
            )
        })?;
        Ok(Some(Xcode {
            sdk,
            clang: found.into(),
        }))
    }

    /// What runs `cc <args>`: clang, with the SDK in its environment.
    pub(super) fn cc(&self, args: &[String]) -> Command {
        let mut command = Command::new("xcrun");
        command.args(["--sdk", self.sdk, "clang"]).args(args);
        command
    }

    /// The directory that clang's own headers are in: its toolchain's `usr`.
    pub(super) fn headers(&self) -> &Path {
        (self.clang.ancestors().nth(2)).unwrap_or(&self.clang)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode_compiles_for_ios_alone() {
        assert!(builds("aarch64-apple-ios-sim") && builds("aarch64-apple-ios"));
        for zig in ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"] {
            assert!(!builds(zig) && Xcode::find(zig).unwrap().is_none());
        }
        let named = target_name("aarch64-apple-ios-sim");
        assert_eq!(named, "arm64-apple-ios17.4-simulator");
        let xcode = Xcode {
            sdk: "iphonesimulator",
            clang: "/X/XcodeDefault.xctoolchain/usr/bin/clang".into(),
        };
        let usr = Path::new("/X/XcodeDefault.xctoolchain/usr");
        assert_eq!(xcode.headers(), usr);
        let cc = xcode.cc(&["-c".to_string()]);
        let args: Vec<_> = cc.get_args().collect();
        assert_eq!(args, ["--sdk", "iphonesimulator", "clang", "-c"]);
    }
}
