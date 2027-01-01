//! The packages that a debug build may check with std, in std's unit, before the program that uses
//! them (velt_sema `units::at`): official ones, each in the version that was tested.
//!
//! What a package calls itself is not enough: another repository may have one of the name and version,
//! and a commit between two releases says the version of the one before, as may the next release itself.
//! So only a package of the registry we publish to counts, where a version is one content for good, or
//! one from our repository at the tag of the running velt's own release: the tests ran on that commit's.
//! A velt that is no release has none from the repository.
//!
//! One from anywhere else (a directory, a branch, another release's tag) counts when its files are those
//! that were tested, byte for byte ([`has_tested_contents`]): the ones of the source tree this velt was
//! built from. They are read each time a check looks for its unit, and nothing is remembered of them by
//! their sizes or times; and what the program loaded of them is held against that
//! ([`crate::PackageGraph::stored`]).

use std::sync::OnceLock;

use crate::locations::DEFAULT_REGISTRY;
use crate::manifest::{directory_of, renamed_package};

/// Where our packages are released, each at the tag of the velt it was released with.
const REPOSITORY: &str = "https://github.com/velt-lang/velt";

static RELEASE: OnceLock<String> = OnceLock::new();

/// The contents of `http-server` that were tested ([`crate::tested_files::of_all`]).
static HTTP_SERVER: OnceLock<String> = OnceLock::new();

/// The `http-server` with the contents `sum` was tested with the running velt; none where it is empty.
pub fn set_http_server(sum: &str) {
    let _ = HTTP_SERVER.set(sum.to_string());
}

/// Was the package `name` with the contents `sum` tested?
pub(crate) fn has_tested_contents(name: &str, sum: &str) -> bool {
    let tested = HTTP_SERVER.get().map_or("", String::as_str);
    !tested.is_empty() && tested == sum && TESTED.iter().any(|t| t.name == name)
}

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
const TESTED: &[Tested] = &[Tested {
    name: "velt/net/http/server",
    version: "0.1.0",
    repository: REPOSITORY,
}];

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
        return WithStd::Refused("its files are not those that were tested");
    };
    let Some(git) = source.strip_prefix("git+") else {
        return match source == "registry" && registry == DEFAULT_REGISTRY {
            true => WithStd::Tested,
            false => WithStd::Refused("it is from another registry"),
        };
    };
    let (url, tag, _) = parts(git);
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

/// The repository (as [`plain`] has it), the tag and the directory of a lock's git source, after its
/// `git+`.
fn parts(git: &str) -> (String, Option<&str>, Option<&str>) {
    let git = git.split('#').next().unwrap_or_default();
    let (url, how) = git.split_once('?').unwrap_or((git, ""));
    let of = |key: &str| how.split('&').find_map(|p| p.strip_prefix(key));
    (plain(url), of("tag="), of("path="))
}

/// The packages of our repository that are released with this velt: the directories of `packages`.
const RELEASED: &[&str] = &[
    "cloudflare",
    "gui",
    "host-cloudflare",
    "http-router",
    "http-server",
    "registry-conformance",
    "registry-core",
    "registry-server",
    "velt-cli",
    "velt-launcher",
    "vpm",
];

/// The directory now of the package that an older release had in `directory`.
fn directory_now(directory: &str) -> &str {
    match directory {
        "web" => "http-router",
        same => same,
    }
}

/// Those that an older release had there and that are published from [`DATABASES`] now: their
/// directory then, and their name now.
const MOVED: &[(&str, &str)] = &[
    ("postgres", "velt/db/postgres"),
    ("redis", "velt/db/redis"),
    ("sqlite", "velt/db/sqlite"),
];

/// Where the packages of [`MOVED`] are.
pub const DATABASES: &str = "https://github.com/velt-lang/db";

/// A package of our repository at another release's tag than the running velt's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherRelease {
    /// `v1.2.3`, as the running velt's.
    pub tag: String,
    pub velt: String,
    pub now: Now,
}

/// Where the running velt's release has a package of an older one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Now {
    /// At its own tag.
    Released,
    /// At its own tag, under this name.
    Renamed(&'static str),
    /// In [`DATABASES`], under this name.
    Moved(&'static str),
    /// Nowhere.
    Gone,
}

/// The package `name`, which the lock has from `source`, when it is one of our repository at another
/// release's tag than the running velt's own: that velt may not take its code. `None` also for a
/// velt that is no release.
pub(crate) fn other_release(name: &str, source: Option<&str>) -> Option<OtherRelease> {
    let release = RELEASE.get().map_or("", String::as_str);
    other_release_than(name, source?, release)
}

fn other_release_than(name: &str, source: &str, release: &str) -> Option<OtherRelease> {
    let (url, tag, path) = parts(source.strip_prefix("git+")?);
    let tag = tag.filter(|t| url == plain(REPOSITORY) && !release.is_empty() && *t != release)?;
    let of_name = directory_of(name);
    let directory =
        directory_now(path.map_or(of_name, |p| p.strip_prefix("packages/").unwrap_or(p)));
    let moved = MOVED.iter().find(|(d, _)| *d == directory);
    let renamed = renamed_package(name).filter(|to| directory_of(to) == directory);
    let now = match (moved, renamed) {
        (None, Some(to)) => Now::Renamed(to),
        _ if RELEASED.contains(&directory) => Now::Released,
        (Some((_, name)), _) => Now::Moved(name),
        (None, None) => Now::Gone,
    };
    Some(OtherRelease {
        tag: tag.to_string(),
        velt: release.to_string(),
        now,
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
            other_release_than("velt/net/http/server", source, release).map(|o| (o.tag, o.velt))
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

    /// By its directory where the source has one: a package may be called anything.
    #[test]
    fn a_package_of_an_older_release_is_looked_for_in_this_one() {
        let now = |name: &str, path: &str| {
            let source = format!("git+{REPOSITORY}?tag=v0.6.0{path}#abc");
            other_release_than(name, &source, "v0.7.0").unwrap().now
        };
        assert_eq!(now("server", "&path=packages/http-server"), Now::Released);
        assert_eq!(now("velt/net/http/server", ""), Now::Released);
        for path in ["", "&path=packages/http-server"] {
            let renamed = Now::Renamed("velt/net/http/server");
            assert_eq!(now("http-server", path), renamed, "{path}");
        }
        // One whose directory has another name too.
        assert_eq!(now("w", "&path=packages/web"), Now::Released);
        for path in ["", "&path=packages/web"] {
            let renamed = Now::Renamed("velt/net/http/router");
            assert_eq!(now("web", path), renamed, "{path}");
        }
        assert_eq!(
            now("x", "&path=packages/redis"),
            Now::Moved("velt/db/redis")
        );
        assert_eq!(
            now("web", "&path=packages/redis"),
            Now::Moved("velt/db/redis")
        );
        assert_eq!(now("web", "&path=packages/registry-cloudflare"), Now::Gone);
    }

    #[test]
    fn the_released_packages_are_those_of_this_repository() {
        let packages = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        let mut there: Vec<String> = (std::fs::read_dir(packages).unwrap().flatten())
            .filter(|e| e.path().join(crate::manifest::MANIFEST_FILE).is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        there.sort();
        assert_eq!(there, RELEASED, "RELEASED in crates/vpm/src/with_std.rs");
        assert!(MOVED.iter().all(|(d, _)| !RELEASED.contains(d)));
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
    const DIRECTORIES: &[(&str, &str)] = &[("velt/net/http/server", "http-server")];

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
