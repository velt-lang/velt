//! Where velt keeps shared state: the package cache, and which registry packages come from.
//!
//! `$VELT_HOME` (default `~/.velt`) holds `cache/`. The registry, first match wins:
//!
//! 1. `$VELT_REGISTRY` set to an `http(s)://` URL: that registry server;
//! 2. the root package's `registry: "…"` in `package.velt`, or for a member of a workspace the
//!    workspace's (members leave `registry` to it): [`Locations::with_registry`];
//! 3. `$VELT_REGISTRY` set to a directory: that local directory registry;
//! 4. the public registry, [`DEFAULT_REGISTRY`].
//!
//! `packages/vpm/src/registry/locations.velt` has the same rules, for everything that asks a
//! registry. The compiler compares the result with an install record's ([`crate::record`]), and
//! the editor names a registry to `velt` ([`crate::registry`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The public registry: where packages come from and go to when neither `$VELT_REGISTRY` nor the
/// root package's `registry` names another one.
pub const DEFAULT_REGISTRY: &str = "https://registry.veltpm.com";

/// The environment variable that names the registry.
pub const REGISTRY_VAR: &str = "VELT_REGISTRY";

/// Whether a registry location is a URL rather than a directory, whatever case its scheme is in.
pub fn is_url(s: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        s.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })
}

/// The environment variable `name` as a path, unless it is unset or empty.
fn path_var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `$VELT_HOME`, default `~/.velt`.
pub fn velt_home() -> Result<PathBuf, String> {
    path_var("VELT_HOME")
        .or_else(|| {
            path_var("HOME")
                .or_else(|| path_var("USERPROFILE"))
                .map(|h| h.join(".velt"))
        })
        .ok_or_else(|| "cannot find the home directory; set VELT_HOME".into())
}

/// Registry and cache directories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locations {
    /// The local directory registry.
    pub registry: PathBuf,
    /// Fetched packages and their stamps.
    pub cache: PathBuf,
    /// A remote registry's base URL; when set it replaces the local `registry` directory.
    pub remote: Option<String>,
    /// `remote` is [`DEFAULT_REGISTRY`] only because nothing named a registry: the root
    /// package's `registry` replaces it ([`Locations::with_registry`]).
    pub remote_is_default: bool,
    /// The registry's URL of every package under a root, by root ([`Locations::for_name`]).
    pub registries: BTreeMap<String, String>,
}

impl Locations {
    /// Everything under one home directory (`<home>/registry`, `<home>/cache`).
    pub fn under(home: &Path) -> Locations {
        Locations {
            registry: home.join("registry"),
            cache: home.join("cache"),
            remote: None,
            remote_is_default: false,
            registries: BTreeMap::new(),
        }
    }

    /// Locations from `$VELT_HOME` and `$VELT_REGISTRY`: a URL, a directory, or unset for
    /// [`DEFAULT_REGISTRY`].
    pub fn from_env() -> Result<Locations, String> {
        Ok(Locations::from_vars(velt_home()?, path_var(REGISTRY_VAR)))
    }

    /// [`Locations::from_env`] with `$VELT_HOME` resolved to `home` and `$VELT_REGISTRY`'s value.
    /// The cache is under `home` without `.` and `..`, as `velt` names it in an install record
    /// (packages/vpm/src/registry/locations.velt joins the two).
    pub fn from_vars(home: PathBuf, velt_registry: Option<PathBuf>) -> Locations {
        let mut loc = Locations::under(&crate::relpath::normalize(&home));
        match velt_registry {
            Some(reg) if is_url(&reg.to_string_lossy()) => {
                loc.remote = Some(reg.to_string_lossy().into_owned());
            }
            Some(dir) => loc.registry = dir,
            None => {
                loc.remote = Some(DEFAULT_REGISTRY.to_string());
                loc.remote_is_default = true;
            }
        }
        loc
    }

    /// Apply a package's or workspace's `registry` URL: it replaces a local directory registry
    /// and the default one, but not a registry `$VELT_REGISTRY` names by URL.
    pub fn with_registry(mut self, registry: Option<&str>) -> Locations {
        if let Some(url) = registry {
            if self.remote.is_none() || self.remote_is_default {
                self.remote = Some(url.to_string());
                self.remote_is_default = false;
            }
        }
        self
    }

    /// The registry `registries` names for package `name`'s root. Roots that differ only in `-` and
    /// `_` are one, as they are to a registry.
    pub fn own_registry(&self, name: &str) -> Option<&str> {
        let spelled = |root: &str| root.replace('-', "_");
        let root = spelled(crate::manifest::root_of(name));
        let mut own = self
            .registries
            .iter()
            .filter(|(key, _)| spelled(key) == root);
        own.next().map(|(_, url)| url.as_str())
    }

    /// Where package `name` comes from: its root's registry when `registries` names one, and only
    /// that, so a public package can't stand in for a private one. Not even `$VELT_REGISTRY`
    /// replaces it.
    pub fn for_name(&self, name: &str) -> Locations {
        let mut loc = self.clone();
        if let Some(url) = self.own_registry(name) {
            loc.remote = Some(url.to_string());
            loc.remote_is_default = false;
        }
        loc
    }

    /// The registry's URL or directory.
    pub fn describe(&self) -> String {
        match &self.remote {
            Some(url) => url.clone(),
            None => self.registry.display().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roots_packages_come_from_its_registry_only() {
        let mut loc = Locations::from_vars("/h".into(), Some("https://env.example".into()));
        (loc.registries).insert("acme".into(), "https://acme.example".into());
        (loc.registries).insert("my-corp".into(), "https://corp.example".into());
        assert_eq!(
            loc.own_registry("my_corp/auth"),
            Some("https://corp.example")
        );
        for name in ["acme", "acme/auth", "acme/auth/keys"] {
            let own = loc.for_name(name);
            assert_eq!(own.remote.as_deref(), Some("https://acme.example"));
        }
        for name in ["json", "acme-x", "velt/acme", "acmex/a"] {
            let other = loc.for_name(name);
            assert_eq!(other.remote.as_deref(), Some("https://env.example"));
        }
    }

    const NAMED: Option<&str> = Some("https://r.example");

    #[test]
    fn with_nothing_set_the_registry_is_veltpm() {
        let loc = Locations::from_vars("/h".into(), None);
        assert_eq!(loc.describe(), DEFAULT_REGISTRY);
        assert_eq!(loc.cache, Path::new("/h/cache"));
        // A package without `registry` keeps the default, and one with it replaces it.
        assert_eq!(loc.clone().with_registry(None), loc);
        let named = loc.with_registry(NAMED);
        assert_eq!(named.remote.as_deref(), NAMED);
        assert!(!named.remote_is_default);
    }

    /// `VELT_HOME=app/../home` named a cache that no install record matched, so every build
    /// failed with "… is not up to date".
    #[test]
    fn the_cache_is_under_velt_home_without_dots() {
        let loc = Locations::from_vars("/w/app/../home/./x/..".into(), None);
        assert_eq!(loc.cache, Path::new("/w/home/cache"));
    }

    #[test]
    fn velt_registry_set_to_a_directory_is_a_local_registry() {
        let dir = PathBuf::from("/shared/registry");
        let loc = Locations::from_vars("/h".into(), Some(dir.clone()));
        assert_eq!((loc.remote.as_deref(), &loc.registry), (None, &dir));
        assert_eq!(loc.describe(), dir.display().to_string());
        assert_eq!(loc.with_registry(NAMED).remote.as_deref(), NAMED);
    }

    #[test]
    fn velt_registry_set_to_a_url_is_that_registry_even_over_the_manifests() {
        let url = "https://registry-staging.veltpm.com";
        let loc = Locations::from_vars("/h".into(), Some(url.into()));
        assert_eq!(loc.with_registry(NAMED).describe(), url);
        assert!(is_url("https://x") && is_url("HTTPS://X") && is_url("Http://x"));
        assert!(!is_url("C:/x") && !is_url("https:/x") && !is_url("httpé://x"));
    }
}
