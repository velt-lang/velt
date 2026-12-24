//! The macOS SDK's libraries for the bundled `ld64.lld` ([`crate::host_libs`]): roots after the
//! kit, for the libraries and frameworks it hasn't.
//!
//! An SDK holds text stubs (`.tbd`) that name the targets they are for, and lld refuses a stub
//! with a target it doesn't know as a malformed file: the macOS 27 SDK's have `arm64e.x1-macos`.
//! So the stubs a program needs, and those that they re-export, are copied without other targets
//! than [`KNOWN`] into a root of their own, before the SDK. One without such a target is used as
//! it is.

use std::borrow::Cow;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The architectures and platforms a Mac program links for, which every lld with a macOS port
/// knows.
const KNOWN: ([&str; 4], [&str; 2]) = (
    ["x86_64", "x86_64h", "arm64", "arm64e"],
    ["macos", "maccatalyst"],
);

/// The roots of a link, `-syslibroot` after the kit's. The copies are removed with it.
pub(crate) struct Roots {
    sdk: PathBuf,
    copies: Option<PathBuf>,
}

impl Roots {
    /// The roots for the libraries `libs` (`-lz`, `-framework Metal`) from `sdk`; copies go to
    /// `copies`, made when there are any.
    pub(crate) fn new(sdk: PathBuf, libs: &[OsString], copies: PathBuf) -> Result<Roots, String> {
        let mut stubs = named_stubs(libs);
        let mut roots = Roots { sdk, copies: None };
        let mut next = 0;
        while let Some(stub) = stubs.get(next).cloned() {
            next += 1;
            // lld says what is missing.
            let Ok(text) = std::fs::read_to_string(roots.sdk.join(&stub)) else {
                continue;
            };
            for other in re_exported(&text) {
                if !stubs.contains(&other) {
                    stubs.push(other);
                }
            }
            if let Cow::Owned(known) = known_targets(&text) {
                roots.copies = Some(copies.clone());
                let file = copies.join(&stub);
                file.parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&file, known))
                    .map_err(|e| format!("cannot write `{}`: {e}", file.display()))?;
            }
        }
        Ok(roots)
    }

    pub(crate) fn args(&self) -> Vec<OsString> {
        (self.copies.iter().chain([&self.sdk]))
            .flat_map(|root| ["-syslibroot".into(), root.into()])
            .collect()
    }
}

impl Drop for Roots {
    fn drop(&mut self) {
        if let Some(copies) = &self.copies {
            let _ = std::fs::remove_dir_all(copies);
        }
    }
}

/// The SDK's stub files, by their paths in it, of the libraries `libs`.
fn named_stubs(libs: &[OsString]) -> Vec<PathBuf> {
    let mut libs = libs.iter().map(|l| l.to_string_lossy());
    let mut out = vec![];
    while let Some(lib) = libs.next() {
        out.extend(match lib.strip_prefix("-l") {
            Some(name) => Some(format!("usr/lib/lib{name}.tbd").into()),
            None => (libs.next())
                .map(|f| format!("System/Library/Frameworks/{f}.framework/{f}.tbd").into()),
        });
    }
    out
}

/// The stubs of the libraries `text` re-exports: `/usr/lib/libobjc.A.dylib` is
/// `usr/lib/libobjc.A.tbd`, a framework's `…/Versions/A/CoreFoundation` that with `.tbd`.
fn re_exported(text: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    for section in text.split("\nreexported-libraries:").skip(1) {
        // Its entries are indented; the next key isn't.
        let end = (section.match_indices('\n'))
            .find(|(i, _)| !section[i + 1..].starts_with([' ', '-', '\n']))
            .map_or(section.len(), |(i, _)| i);
        for (_, items) in flow_lists(&section[..end], "libraries:") {
            out.extend(items.into_iter().filter_map(|item| {
                let path = item.trim_matches(['\'', '"']).strip_prefix('/')?;
                Some(Path::new(path).with_extension("tbd"))
            }));
        }
    }
    out
}

/// `text` (a stub) without the targets lld may not know.
fn known_targets(text: &str) -> Cow<'_, str> {
    let known = |target: &str| {
        (target.split_once('-')).is_some_and(|(a, p)| KNOWN.0.contains(&a) && KNOWN.1.contains(&p))
    };
    let mut out = String::new();
    let mut copied = 0;
    for (range, items) in flow_lists(text, "targets:") {
        if items.iter().all(|t| known(t)) {
            continue;
        }
        let kept: Vec<&str> = items.into_iter().filter(|t| known(t)).collect();
        out.push_str(&text[copied..range.start]);
        out.push_str(&format!("[ {} ]", kept.join(", ")));
        copied = range.end;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// The lists `[ a, b ]`, on one line or several, after each `key` in `text`: where they are and
/// their items.
fn flow_lists<'t>(text: &'t str, key: &str) -> Vec<(std::ops::Range<usize>, Vec<&'t str>)> {
    let mut out = vec![];
    for (at, _) in text.match_indices(key) {
        let from = at + key.len();
        let rest = &text[from..];
        let start = rest.len() - rest.trim_start().len();
        if !rest[start..].starts_with('[') {
            continue;
        }
        let Some(len) = rest[start..].find(']') else {
            continue;
        };
        let items = rest[start + 1..start + len].split(',').map(str::trim);
        let items = items.filter(|i| !i.is_empty()).collect();
        out.push((from + start..from + start + len + 1, items));
    }
    out
}

/// The macOS SDK: `$SDKROOT`, else that of the developer directory chosen (`$DEVELOPER_DIR`,
/// `xcode-select`) or of the command line tools or an Xcode where they are installed. Looked up
/// without `xcrun`, which asks to install the tools where there are none. An error when `$SDKROOT`
/// names none, as with `cc`.
pub(crate) fn find() -> Result<Option<PathBuf>, String> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let is_sdk = |d: &PathBuf| d.join("usr/lib").is_dir();
    if let Some(root) = env("SDKROOT").map(PathBuf::from) {
        return match is_sdk(&root) {
            true => Ok(Some(root)),
            false => Err(format!(
                "$SDKROOT is `{}`, which is no macOS SDK",
                root.display()
            )),
        };
    }
    let developer = [
        env("DEVELOPER_DIR").map(PathBuf::from),
        Some("/var/db/xcode_select_link".into()),
        Some("/var/select/developer_dir".into()),
        Some("/Library/Developer/CommandLineTools".into()),
        Some("/Applications/Xcode.app/Contents/Developer".into()),
    ];
    let sdks = developer.into_iter().flatten().flat_map(|d| {
        [
            d.join("SDKs/MacOSX.sdk"),
            d.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"),
        ]
    });
    Ok({ sdks }.find(is_sdk))
}

#[cfg(test)]
#[path = "macos_sdk_tests.rs"]
mod tests;
