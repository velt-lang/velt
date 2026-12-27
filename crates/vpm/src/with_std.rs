//! The packages that a debug build may check with std, in std's unit, before the program that uses
//! them (velt_sema `units::at`): official ones, each in the version that was tested.
//!
//! What a package calls itself is not enough: another repository may have one of the name and version,
//! and a commit between two releases says the version of the one before, as may the next release itself.
//! So only a package of the registry we publish to counts, where a version is one content for good, or
//! one from our repository at the tag of the running velt's own release: the tests ran on that commit's.
//! A velt that is no release has none from the repository.

use std::sync::OnceLock;

use crate::locations::DEFAULT_REGISTRY;

/// Where our packages are released, each at the tag of the velt it was released with.
const REPOSITORY: &str = "https://github.com/velt-lang/velt";

static RELEASE: OnceLock<String> = OnceLock::new();

/// The running velt is the release of `tag` (`v1.2.3`), or none (empty).
pub fn set_release(tag: &str) {
    let _ = RELEASE.set(tag.to_string());
}

/// A package that was tested so.
struct Tested {
    name: &'static str,
    version: &'static str,
    /// The git repository its releases are tagged in.
    repository: &'static str,
}

/// An entry changes only together with the tests both ways: every program that uses the package,
/// checked and run whole and with the package in the unit, has the same output and errors.
/// Another version is checked with the program, as every package that isn't listed is.
const TESTED: &[Tested] = &[
    Tested {
        name: "velt/net/http/server",
        version: "0.1.0",
        repository: REPOSITORY,
    },
    // What it is called until it has that name (#6365): `velt new --template api` depends on it from
    // the repository, at the toolchain's release.
    Tested {
        name: "http-server",
        version: "0.1.0",
        repository: REPOSITORY,
    },
];

/// Is a package one of them?
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WithStd {
    /// None of that name is.
    #[default]
    Unlisted,
    Tested,
    /// One of that name is, and this isn't it: why.
    Refused(&'static str),
}

/// Is the package `name` in `version` one of them, which the lock has from `source` (velt.lock.json:
/// `registry`, `git+<url>?tag=…#<commit>`; `None` for a path) and `registry` is the one in use?
pub(crate) fn tested(name: &str, version: &str, source: Option<&str>, registry: &str) -> WithStd {
    let release = RELEASE.get().map_or("", String::as_str);
    tested_in(TESTED, (name, version), source, registry, release)
}

fn tested_in(
    list: &[Tested],
    (name, version): (&str, &str),
    source: Option<&str>,
    registry: &str,
    release: &str,
) -> WithStd {
    let of_name: Vec<&Tested> = list.iter().filter(|t| t.name == name).collect();
    if of_name.is_empty() {
        return WithStd::Unlisted;
    }
    let Some(tested) = of_name.iter().find(|t| t.version == version) else {
        return WithStd::Refused("this version of it was not tested in std's unit");
    };
    let Some(source) = source else {
        return WithStd::Refused("its files can be edited");
    };
    let Some(git) = source.strip_prefix("git+") else {
        return match source == "registry" && registry == DEFAULT_REGISTRY {
            true => WithStd::Tested,
            false => WithStd::Refused("it is from another registry"),
        };
    };
    let (url, tag) = url_and_tag(git);
    if url != plain(tested.repository) {
        return WithStd::Refused("it is from another repository");
    }
    match tag {
        None => WithStd::Refused("it is not at a release's tag"),
        Some(_) if release.is_empty() => WithStd::Refused("this velt is no release itself"),
        Some(tag) if tag == release => WithStd::Tested,
        Some(_) => WithStd::Refused("it is of another release than this velt"),
    }
}

/// A repository's address without what two ways of writing it differ in.
fn plain(url: &str) -> String {
    let url = url.trim_end_matches('/');
    url.strip_suffix(".git").unwrap_or(url).to_ascii_lowercase()
}

/// The repository (as [`plain`] has it) and the tag of a lock's git source, after its `git+`.
fn url_and_tag(git: &str) -> (String, Option<&str>) {
    let git = git.split('#').next().unwrap_or_default();
    let (url, how) = git.split_once('?').unwrap_or((git, ""));
    let tag = how.split('&').find_map(|p| p.strip_prefix("tag="));
    (plain(url), tag)
}

/// The tag a package of our repository is at, which the lock has from `source`, and the running
/// velt's own release, when they are two: that velt may not take the package's code. `None` also for
/// a velt that is no release.
pub(crate) fn other_release(source: Option<&str>) -> Option<OtherRelease> {
    let release = RELEASE.get().map_or("", String::as_str);
    other_release_than(source?, release)
}

/// What [`other_release`] says: two tags, `v1.2.3`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherRelease {
    pub tag: String,
    /// The running velt's.
    pub velt: String,
}

fn other_release_than(source: &str, release: &str) -> Option<OtherRelease> {
    let (url, tag) = url_and_tag(source.strip_prefix("git+")?);
    let tag = tag.filter(|t| url == plain(REPOSITORY) && !release.is_empty() && *t != release)?;
    Some(OtherRelease {
        tag: tag.to_string(),
        velt: release.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &[Tested] = &[Tested {
        name: "velt/server",
        version: "0.1.0",
        repository: "https://github.com/velt-lang/velt",
    }];

    fn is(name: &str, version: &str, source: &str) -> WithStd {
        let package = (name, version);
        tested_in(LIST, package, Some(source), DEFAULT_REGISTRY, "v0.7.0")
    }

    /// Two releases may have a package under one version with other code.
    #[test]
    fn of_the_repository_only_this_velt_s_release_counts() {
        let at = |tag: &str, release: &str| {
            let source = format!("git+https://github.com/velt-lang/velt?tag={tag}&path=p#abc");
            let package = ("velt/server", "0.1.0");
            tested_in(LIST, package, Some(&source), DEFAULT_REGISTRY, release)
        };
        assert_eq!(at("v0.7.0", "v0.7.0"), WithStd::Tested);
        for tag in ["v0.6.0", "v0.7.0-rc.1", "v0.7", "v0.7.01"] {
            let other = WithStd::Refused("it is of another release than this velt");
            assert_eq!(at(tag, "v0.7.0"), other, "{tag}");
        }
        let none = WithStd::Refused("this velt is no release itself");
        assert_eq!(at("v0.7.0", ""), none);
        // The registry has one content for a version.
        let package = ("velt/server", "0.1.0");
        let registry = tested_in(LIST, package, Some("registry"), DEFAULT_REGISTRY, "");
        assert_eq!(registry, WithStd::Tested);
    }

    #[test]
    fn a_package_of_ours_at_another_tag_is_of_another_release() {
        let of = |source: &str, release: &str| {
            other_release_than(source, release).map(|o| (o.tag, o.velt))
        };
        let ours = "git+https://github.com/velt-lang/velt";
        let two = Some(("v0.6.0".to_string(), "v0.7.0".to_string()));
        for source in ["?tag=v0.6.0&path=p#abc", ".git?path=p&tag=v0.6.0#abc"] {
            assert_eq!(of(&format!("{ours}{source}"), "v0.7.0"), two, "{source}");
        }
        for (source, release) in [
            (format!("{ours}?tag=v0.7.0#abc"), "v0.7.0"),
            // A velt that is no release has none to name.
            (format!("{ours}?tag=v0.6.0#abc"), ""),
            (format!("{ours}?branch=main#abc"), "v0.7.0"),
            (format!("{ours}-2?tag=v0.6.0#abc"), "v0.7.0"),
            ("registry".to_string(), "v0.7.0"),
        ] {
            assert_eq!(of(&source, release), None, "{source} {release}");
        }
    }

    /// Of a registry the published one, of a repository a release's tag.
    #[test]
    fn only_what_was_released_counts() {
        let git = "git+https://github.com/velt-lang/velt";
        for source in [
            "registry".to_string(),
            format!("{git}?tag=v0.7.0&path=packages/server&sparse=1#abc"),
            format!("{git}.git?path=packages/server&tag=v0.7.0#abc"),
        ] {
            assert_eq!(
                is("velt/server", "0.1.0", &source),
                WithStd::Tested,
                "{source}"
            );
        }
        // A commit between two releases, whose version is the last one's.
        for between in ["?branch=main&path=p#abc", "?rev=abc#abc", "#abc"] {
            assert_eq!(
                is("velt/server", "0.1.0", &format!("{git}{between}")),
                WithStd::Refused("it is not at a release's tag"),
                "{between}"
            );
        }
        // A fork, also one whose address begins like ours.
        for fork in [
            "https://github.com/other/velt",
            "https://github.com/velt-lang/velt-2",
        ] {
            assert_eq!(
                is(
                    "velt/server",
                    "0.1.0",
                    &format!("git+{fork}?tag=v0.7.0#abc")
                ),
                WithStd::Refused("it is from another repository"),
                "{fork}"
            );
        }
    }

    /// Where a listed package is in this repository.
    const DIRECTORIES: &[(&str, &str)] = &[
        ("velt/net/http/server", "http-server"),
        ("http-server", "http-server"),
    ];

    /// A release of a listed package has to test it again and change its entry.
    #[test]
    fn a_listed_package_has_the_version_that_was_tested() {
        let packages = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        for Tested { name, version, .. } in TESTED {
            let (_, directory) = (DIRECTORIES.iter())
                .find(|(n, _)| n == name)
                .unwrap_or_else(|| panic!("where is {name}?"));
            let manifest = crate::Manifest::from_dir(&packages.join(directory)).unwrap();
            assert_eq!(
                manifest.package.version, *version,
                "{name} has another version than the one tested in std's unit: run its programs \
                 both ways (`VELT_UNITS_PACKAGES=all`, tests/units_packages.rs) and change its \
                 entry in crates/vpm/src/with_std.rs"
            );
        }
    }

    #[test]
    fn another_version_name_or_place_is_not_tested() {
        let refused = |w: WithStd| matches!(w, WithStd::Refused(_));
        assert!(refused(is("velt/server", "0.1.1", "registry")));
        assert_eq!(is("server", "0.1.0", "registry"), WithStd::Unlisted);
        assert!(refused(tested_in(
            LIST,
            ("velt/server", "0.1.0"),
            None,
            DEFAULT_REGISTRY,
            "v0.7.0"
        )));
        let own = tested_in(
            LIST,
            ("velt/server", "0.1.0"),
            Some("registry"),
            "/srv/registry",
            "v0.7.0",
        );
        assert_eq!(own, WithStd::Refused("it is from another registry"));
    }
}
