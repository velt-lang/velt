//! Linking for iOS: Xcode's clang as the linker, on a Mac. `xcrun --sdk <sdk> clang` is the one
//! of the Xcode in use (`xcode-select`, `$DEVELOPER_DIR`), which finds the SDK, its libraries and
//! frameworks and clang's own run-time library by itself. There is no link kit that stands in for
//! the SDK: a program for a phone calls UIKit, and only Xcode has its stubs, the simulator and the
//! signing. What `velt target add` installs is the runtime library alone.

use std::ffi::OsString;
use std::process::Command;

use velt_common::target::{self, System};

use crate::{linker_override, TargetOs};

/// Why a link for iOS can't run on this machine, off a Mac.
pub(crate) fn refusal(target: &str, host: TargetOs) -> Option<String> {
    (host != TargetOs::MacOs).then(|| {
        format!(
            "a program for `{target}` is linked by Xcode, which has the system's libraries and the \
             simulator: run this build on a Mac with Xcode (`--emit obj` makes the program's \
             object on any machine)"
        )
    })
}

/// The SDK `xcrun` is asked for.
fn sdk(target: &str) -> &'static str {
    match System::of(target) {
        Some(System::Ios { simulator: true }) => "iphonesimulator",
        _ => "iphoneos",
    }
}

/// The linker: Xcode's clang, or `$VELT_LINKER`, which is given the same arguments.
pub(crate) fn linker(target: &str) -> Command {
    linker_override().unwrap_or_else(|| {
        let mut cmd = Command::new("xcrun");
        cmd.args(["--sdk", sdk(target), "clang"]);
        cmd
    })
}

/// What tells clang the system: the architecture, the oldest iOS the program runs on and the
/// simulator, all in its triple, which a clang for another system of Apple's takes too.
pub(crate) fn target_args(target: &str) -> [OsString; 2] {
    let requested = std::env::var("IPHONEOS_DEPLOYMENT_TARGET").ok();
    let oldest = oldest(requested.as_deref());
    [
        "-target".into(),
        target::clang_triple(target, &oldest).into(),
    ]
}

/// The oldest iOS the program runs on: `$IPHONEOS_DEPLOYMENT_TARGET`, as Xcode sets it, raised to
/// the runtime's.
fn oldest(requested: Option<&str>) -> String {
    let (major, minor) = target::IOS_OLDEST;
    let floor = (u32::from(major), u32::from(minor), 0);
    crate::system::newer_version(requested, floor).map_or_else(target::ios_oldest, str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode_links_for_the_simulator_and_the_device() {
        assert_eq!(sdk("aarch64-apple-ios-sim"), "iphonesimulator");
        assert_eq!(sdk("aarch64-apple-ios"), "iphoneos");
        let off = refusal("aarch64-apple-ios-sim", TargetOs::Linux).unwrap();
        assert!(off.contains("on a Mac with Xcode"), "{off}");
        assert_eq!(refusal("aarch64-apple-ios-sim", TargetOs::MacOs), None);
    }

    #[test]
    fn the_oldest_ios_is_raised_only() {
        for (requested, version) in [
            (None, "15.0"),
            (Some("17.4"), "17.4"),
            (Some("13.0"), "15.0"),
            (Some("15.0"), "15.0"),
            (Some("latest"), "15.0"),
        ] {
            assert_eq!(oldest(requested), version, "{requested:?}");
        }
    }
}
