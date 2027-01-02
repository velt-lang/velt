//! The SDK an Apple target's library compiles against: for iOS always (`xcode.rs`), for macOS when it
//! has Objective-C sources or links a framework: Cocoa's headers, and the C headers they include, are the SDK's, and zig
//! ships none of them. Other libraries compile with zig's headers alone, on every machine.

use std::path::{Path, PathBuf};

use velt_common::target::System;

use crate::manifest::CLibraryConfig;

/// Does the library (`config` for `target`, linking `links`) compile against Apple's SDK?
pub(super) fn needed(target: &str, config: &CLibraryConfig, links: &[String]) -> bool {
    super::xcode::builds(target)
        || target.contains("-apple-")
            && (config.sources.iter().any(|s| s.ends_with(".m"))
                || links.iter().any(|l| l.starts_with("framework:")))
}

/// The name of `target`'s SDK, as `xcrun` takes it.
pub(super) fn name(target: &str) -> &'static str {
    match System::of(target) {
        Some(System::Ios { simulator: true }) => "iphonesimulator",
        Some(System::Ios { simulator: false }) => "iphoneos",
        _ => "macosx",
    }
}

/// What `xcrun --sdk <sdk> <args>` prints, `None` where it fails or there is no `xcrun`.
pub(super) fn xcrun(sdk: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("xcrun")
        .args(["--sdk", sdk])
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `target`'s SDK: for macOS `SDKROOT`, else the one `xcrun` names.
pub(in crate::native) fn find(target: &str) -> Result<PathBuf, String> {
    let sdk = name(target);
    let given = std::env::var_os("SDKROOT").filter(|s| sdk == "macosx" && !s.is_empty());
    let path = match given {
        Some(p) => PathBuf::from(p),
        None if sdk == "macosx" => xcrun(sdk, &["--show-sdk-path"])
            .map(PathBuf::from)
            .ok_or_else(|| format!("{NEEDS}: no SDK was found (`xcrun --show-sdk-path`); install Xcode's command line tools (`xcode-select --install`) on a Mac, or set SDKROOT to an SDK"))?,
        None => xcrun(sdk, &["--show-sdk-path"]).map(PathBuf::from).ok_or_else(|| {
            format!("it is compiled against the SDK `{sdk}`, and `xcrun --sdk {sdk} --show-sdk-path` names none: build it on a Mac with Xcode")
        })?,
    };
    if !path.join("SDKSettings.json").is_file() {
        return Err(format!(
            "{NEEDS}: `{}` is no macOS SDK (it has no SDKSettings.json); set SDKROOT to an SDK",
            path.display()
        ));
    }
    Ok(path.canonicalize().unwrap_or(path))
}

const NEEDS: &str =
    "it compiles Objective-C or links a framework, which needs the macOS SDK's headers";

/// The SDK's version (its SDKSettings.json's `"Version"`), part of the bundle's key: another
/// SDK's headers may build other code.
pub(super) fn version(sdk: &Path) -> String {
    let settings = std::fs::read_to_string(sdk.join("SDKSettings.json")).unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&settings)
        .ok()
        .and_then(|v| v.get("Version")?.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// zig's arguments for a compile against `sdk`: its headers ahead of zig's own C library headers,
/// whose Apple copy lacks some the SDK's frameworks include (`libDER/DERItem.h`), and its
/// frameworks.
pub(super) fn compile_args(sdk: &str) -> Vec<String> {
    vec![
        "-isysroot".to_string(),
        sdk.to_string(),
        "-isystem".to_string(),
        format!("{sdk}/usr/include"),
        "-iframework".to_string(),
        format!("{sdk}/System/Library/Frameworks"),
    ]
}
