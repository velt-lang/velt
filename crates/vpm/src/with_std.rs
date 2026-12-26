//! The packages that a debug build may check with std, in std's unit, before the program that uses
//! them (velt_sema `units::at`): official ones, each in the version that was tested.
//!
//! What a package calls itself is not enough: another repository may have one of the name and version,
//! and a commit between two releases says the version of the one before. So only a package of the
//! registry we publish to counts, or one from our repository at a tag, which a release sets.

use crate::locations::DEFAULT_REGISTRY;

/// A package that was tested so.
struct Tested {
    name: &'static str,
    version: &'static str,
    /// The git repository its releases are tagged in.
    repository: &'static str,
    /// Its modules (paths in `src/`) that a program imports by themselves and that nothing the
    /// package's `lib` imports leads to. The unit has them whatever a program imports, so that all
    /// programs with the package start from one.
    modules: &'static [&'static str],
}

/// An entry changes only together with the tests both ways: every program that uses the package,
/// checked and run whole and with the package in the unit, has the same output and errors.
/// Another version is checked with the program, as every package that isn't listed is.
const TESTED: &[Tested] = &[
    Tested {
        name: "velt/net/http/server",
        version: "0.1.0",
        repository: "https://github.com/velt-lang/velt",
        modules: &["websocket"],
    },
    // What it is called until it has that name (#6365): `velt new --template api` depends on it from
    // the repository, at the toolchain's release.
    Tested {
        name: "http-server",
        version: "0.1.0",
        repository: "https://github.com/velt-lang/velt",
        modules: &["websocket"],
    },
];

/// The modules (paths in `src/`) of the package `name` that std's unit has besides those its `lib`
/// leads to.
pub(crate) fn modules(name: &str) -> &'static [&'static str] {
    let of_name = TESTED.iter().find(|t| t.name == name);
    of_name.map_or(&[], |t| t.modules)
}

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
    tested_in(TESTED, name, version, source, registry)
}

fn tested_in(
    list: &[Tested],
    name: &str,
    version: &str,
    source: Option<&str>,
    registry: &str,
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
    let git = git.split('#').next().unwrap_or_default();
    let (url, how) = git.split_once('?').unwrap_or((git, ""));
    let plain = |url: &str| {
        let url = url.trim_end_matches('/');
        url.strip_suffix(".git").unwrap_or(url).to_ascii_lowercase()
    };
    if plain(url) != plain(tested.repository) {
        return WithStd::Refused("it is from another repository");
    }
    match how.split('&').any(|p| p.starts_with("tag=")) {
        true => WithStd::Tested,
        false => WithStd::Refused("it is not at a release's tag"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &[Tested] = &[Tested {
        name: "velt/server",
        version: "0.1.0",
        repository: "https://github.com/velt-lang/velt",
        modules: &[],
    }];

    fn is(name: &str, version: &str, source: &str) -> WithStd {
        tested_in(LIST, name, version, Some(source), DEFAULT_REGISTRY)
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
            "velt/server",
            "0.1.0",
            None,
            DEFAULT_REGISTRY
        )));
        let own = tested_in(
            LIST,
            "velt/server",
            "0.1.0",
            Some("registry"),
            "/srv/registry",
        );
        assert_eq!(own, WithStd::Refused("it is from another registry"));
    }
}
