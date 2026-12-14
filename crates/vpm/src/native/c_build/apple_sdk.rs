//! The macOS SDK an Apple target's library compiles against when it has Objective-C sources or
//! links a framework: Cocoa's headers, and the C headers they include, are the SDK's, and zig
//! ships none of them. Other libraries compile with zig's headers alone, on every machine.

use std::path::{Path, PathBuf};

use crate::manifest::CLibraryConfig;

/// Does the library (`config` for `target`, linking `links`) compile against the macOS SDK?
pub(super) fn needed(target: &str, config: &CLibraryConfig, links: &[String]) -> bool {
    target.contains("-apple-")
        && (config.sources.iter().any(|s| s.ends_with(".m"))
            || links.iter().any(|l| l.starts_with("framework:")))
}

/// The SDK: `SDKROOT`, else the one `xcrun` names.
pub(super) fn find() -> Result<PathBuf, String> {
    let path = match std::env::var_os("SDKROOT").filter(|s| !s.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => {
            let out = std::process::Command::new("xcrun")
                .args(["--sdk", "macosx", "--show-sdk-path"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .ok_or_else(|| format!("{NEEDS}: no SDK was found (`xcrun --show-sdk-path`); install Xcode's command line tools (`xcode-select --install`) on a Mac, or set SDKROOT to an SDK"))?;
            PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
        }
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
    let field = "\"Version\":\"";
    settings
        .find(field)
        .map(|at| &settings[at + field.len()..])
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("")
        .to_string()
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
