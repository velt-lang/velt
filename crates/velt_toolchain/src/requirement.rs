//! The `velt` field of `package.velt`: which toolchain versions build the package.
//!
//! A bare version is "the newest patch of that minor" (.NET's `latestPatch`): `"0.1"` is any
//! `0.1.x`, `"0.1.3"` is `0.1.3` or a later `0.1.x`, and `"1"` any `1.x`. A requirement with an
//! operator (`"=0.1.3"`, `">=0.1, <0.3"`, `"^1.2"`) means what it means for dependencies. Unlike
//! a dependency, `"1.2"` therefore does not accept `1.3`: a new minor may change the language.
//! The launcher chooses a toolchain by the same rules (`packages/vpm/src/toolchain/`).

use semver::{Version, VersionReq};

/// A parsed `velt` requirement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement(VersionReq);

impl Requirement {
    /// Parse a requirement; the message names the value, so callers prefix it with the field.
    pub fn parse(text: &str) -> Result<Requirement, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("the version requirement is empty (write one such as `\"0.1\"`, or leave the field out)".into());
        }
        let bare = trimmed.starts_with(|c: char| c.is_ascii_digit());
        let source = if bare {
            format!("~{trimmed}")
        } else {
            trimmed.to_string()
        };
        VersionReq::parse(&source)
            .map(Requirement)
            .map_err(|e| format!("`{text}` is not a version requirement: {e}"))
    }

    pub fn matches(&self, version: &Version) -> bool {
        self.0.matches(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepts(req: &str, version: &str) -> bool {
        let version = Version::parse(version).unwrap();
        Requirement::parse(req).unwrap().matches(&version)
    }

    #[test]
    fn a_bare_version_is_the_newest_patch_of_its_minor() {
        assert!(accepts("0.1", "0.1.0") && accepts("0.1", "0.1.9"));
        assert!(!accepts("0.1", "0.2.0") && !accepts("0.1", "0.0.9"));
        assert!(accepts("0.1.3", "0.1.3") && accepts("0.1.3", "0.1.4"));
        assert!(!accepts("0.1.3", "0.1.2") && !accepts("0.1.3", "0.2.0"));
        // Not `^`: a new minor may change the language, also after 1.0.
        assert!(accepts("1.2", "1.2.7") && !accepts("1.2", "1.3.0"));
        // `"1"` is the newest 1.x: written by hand to accept new minors on purpose.
        assert!(accepts("1", "1.0.0") && accepts("1", "1.9.0") && !accepts("1", "2.0.0"));
        assert!(accepts("0", "0.9.0") && !accepts("0", "1.0.0"));
        assert!(accepts(" 0.1 ", "0.1.2"));
    }

    #[test]
    fn operators_mean_what_they_mean_for_dependencies() {
        assert!(accepts("=0.1.3", "0.1.3") && !accepts("=0.1.3", "0.1.4"));
        assert!(accepts(">=0.1, <0.3", "0.2.5") && !accepts(">=0.1, <0.3", "0.3.0"));
        assert!(accepts("^1.2", "1.3.0"));
        assert!(accepts("*", "0.4.0"));
    }

    #[test]
    fn pre_releases_match_only_when_named() {
        assert!(!accepts("0.2", "0.2.0-rc.1"));
        assert!(accepts("0.2.0-rc.1", "0.2.0-rc.1"));
        assert!(accepts("0.2.0-rc.1", "0.2.0"));
    }

    #[test]
    fn garbage_is_an_error_naming_the_value() {
        for bad in ["latest", "0.x.y", "v0.1", "0.1.2.3", "=="] {
            let err = Requirement::parse(bad).unwrap_err();
            assert!(err.contains(&format!("`{bad}`")), "{bad}: {err}");
        }
        for empty in ["", "  "] {
            let err = Requirement::parse(empty).unwrap_err();
            assert!(err.starts_with("the version requirement is empty"), "{err}");
        }
    }
}
