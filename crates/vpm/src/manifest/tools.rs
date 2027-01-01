//! `tools` of `package.velt`: the programs a package brings for the command line of the projects that
//! depend on it (CONTRACT: docs/internals/contracts/manifest.md).
//!
//! ```ts ignore
//! tools: {
//!   pack: { entry: "src/tools/pack.velt", description: "Packs the app for a store" },
//!   config: "src/tools/config.velt",
//! },
//! ```
//!
//! `velt <name>` in such a project runs one, when somebody types it and never otherwise. Here they are
//! names and files: nothing is built or run to read them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::names::is_valid_segment;

/// The longest name of a tool.
pub const MAX_TOOL_NAME: usize = 64;

/// One program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    /// Its root file, `/`-separated from the package's root, below `src/`.
    pub entry: String,
    /// What it does, for `velt --help`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A package's tools by name.
pub type Tools = BTreeMap<String, Tool>;

/// Checks a tool's name: a word of the command line and a file's name on every system.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    if name.len() <= MAX_TOOL_NAME && is_valid_segment(name) {
        return Ok(());
    }
    Err(format!(
        "invalid tool name `{}` (lowercase letters and digits, starting with a letter, with single `-` or `_` \
         between words, at most {MAX_TOOL_NAME}; no device name of Windows)",
        name.escape_default()
    ))
}

/// Checks a tool's file: a module of the package, below `src/`, which is what an archive carries.
pub(crate) fn check_entry(entry: &str) -> Result<(), String> {
    let mut segments = entry.split('/');
    let below = segments.next() == Some("src");
    let mut named = false;
    let inside = !entry.contains(['\\', ':'])
        && segments.all(|s| {
            named = true;
            !s.is_empty() && s != "." && s != ".."
        });
    if !(below && named && inside) {
        return Err(format!(
            "`{entry}`: a tool is a `/`-separated path below `src/` (a package's archive carries only \
             `src/`)"
        ));
    }
    if !crate::sources::is_source_name(entry) {
        return Err(format!(
            "`{entry}`: a tool is a `.velt`, `.ts` or `.tsx` file"
        ));
    }
    Ok(())
}

/// The first of `names` that differs from another only in `-` and `_`, and that one.
pub(crate) fn alike<'a>(names: impl Iterator<Item = &'a String>) -> Option<(&'a str, &'a str)> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for name in names {
        if let Some(first) = seen.insert(name.replace('_', "-"), name) {
            return Some((name, first));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_files() {
        for ok in ["pack", "pack-all", "x9", "a_b", "build"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(MAX_TOOL_NAME + 1);
        for bad in [
            "",
            "Pack",
            "9x",
            "-x",
            "a--b",
            "a b",
            "a/b",
            "con",
            "a.b",
            "é",
            "\u{1b}[31m",
            &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        // Shown in a terminal: no character of its own gets there.
        assert!(!check_name("\u{1b}[31m").unwrap_err().contains('\u{1b}'));
        for ok in ["src/pack.velt", "src/tools/pack.ts", "src/a/b/c.tsx"] {
            assert!(check_entry(ok).is_ok(), "{ok}");
        }
        for (bad, why) in [
            ("tools/pack.velt", "below `src/`"),
            ("src", "below `src/`"),
            ("src/", "below `src/`"),
            ("./src/pack.velt", "below `src/`"),
            ("/src/pack.velt", "below `src/`"),
            ("src/../pack.velt", "below `src/`"),
            ("src//pack.velt", "below `src/`"),
            ("src\\pack.velt", "below `src/`"),
            ("src/c:pack.velt", "below `src/`"),
            ("src/pack.mjs", "`.velt`, `.ts` or `.tsx`"),
            ("src/pack", "`.velt`, `.ts` or `.tsx`"),
        ] {
            let err = check_entry(bad).unwrap_err();
            assert!(err.contains(why), "{bad}: {err}");
        }
    }
}
