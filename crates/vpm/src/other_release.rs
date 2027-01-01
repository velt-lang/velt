//! A package of the velt repository at another release's tag than the running velt's: what it says of
//! that ([`OtherRelease`]). The names here are of packages an older release had under them, for that
//! message alone; no package is treated otherwise for its name.

use std::sync::OnceLock;

use crate::manifest::{directory_of, renamed_package};

/// Where our packages are released, each at the tag of the velt it was released with.
const REPOSITORY: &str = "https://github.com/velt-lang/velt";

static RELEASE: OnceLock<String> = OnceLock::new();

/// The running velt is the release of `tag` (`v1.2.3`), or none (empty).
pub fn set_release(tag: &str) {
    let _ = RELEASE.set(tag.to_string());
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
        assert_eq!(
            there, RELEASED,
            "RELEASED in crates/vpm/src/other_release.rs"
        );
        assert!(MOVED.iter().all(|(d, _)| !RELEASED.contains(d)));
    }
}
