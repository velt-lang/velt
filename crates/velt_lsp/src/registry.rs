//! Registry data for `package.velt` (package indexes and name searches), fetched on background
//! threads so that typing never waits for the network, and cached for the session. A lookup
//! answers at once: the data, "not yet" (a fetch is running; the server asks again shortly), or
//! "unavailable" (the registry could not be reached: the editor stays quiet about it). The `velt`
//! command asks the registry ([`vpm::registry`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vpm::registry::{Hit, Index};
use vpm::Locations;

/// How long fetched data is used before it is fetched again (in the background, while the old
/// data keeps answering).
const FRESH: Duration = Duration::from_secs(300);
/// Most fetches running at once (a slow registry must not collect a thread per keystroke).
const MAX_FETCHES: usize = 4;

/// The answer to a lookup.
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup<T> {
    Ready(T),
    /// A fetch is running.
    Pending,
    /// The registry could not be asked.
    Unavailable,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Index { registry: String, name: String },
    Search { registry: String, query: String },
}

#[cfg(test)]
impl Key {
    fn registry(&self) -> &str {
        match self {
            Key::Index { registry, .. } | Key::Search { registry, .. } => registry,
        }
    }
}

#[derive(Clone)]
enum Value {
    Index(Option<Index>),
    Search(Vec<Hit>),
}

#[derive(Default)]
struct Slot {
    /// The last answer (`Err`: the fetch failed) and when it came.
    value: Option<(Result<Value, ()>, Instant)>,
    fetching: bool,
}

/// The session's registry data.
#[derive(Clone, Default)]
pub struct RegistryData {
    slots: Arc<Mutex<HashMap<Key, Slot>>>,
}

impl RegistryData {
    /// The index of package `name` in `loc`'s registry (`None`: no such package).
    pub fn index(&self, loc: &Locations, name: &str) -> Lookup<Option<Index>> {
        if !vpm::manifest::is_valid_package_name(name) {
            return Lookup::Unavailable; // never a path or URL segment of its own
        }
        let Some(loc) = source_of(loc, name) else {
            return Lookup::Unavailable;
        };
        let key = Key::Index {
            registry: loc.describe(),
            name: name.to_string(),
        };
        let name = name.to_string();
        match self.get(key, move || source::index(&loc, &name).map(Value::Index)) {
            Lookup::Ready(Value::Index(index)) => Lookup::Ready(index),
            Lookup::Ready(Value::Search(_)) => unreachable!("ICE: an index slot holds a search"),
            Lookup::Pending => Lookup::Pending,
            Lookup::Unavailable => Lookup::Unavailable,
        }
    }

    /// The packages of `loc`'s registry that match `query` (by name, keywords or description).
    pub fn search(&self, loc: &Locations, query: &str) -> Lookup<Vec<Hit>> {
        let query = query.trim().to_lowercase();
        // What is typed after a root with a registry of its own is a name of that registry's.
        let Some(loc) = source_of(loc, &query) else {
            return Lookup::Unavailable;
        };
        let key = Key::Search {
            registry: loc.describe(),
            query: query.clone(),
        };
        match self.get(key, move || source::search(&loc, &query).map(Value::Search)) {
            Lookup::Ready(Value::Search(hits)) => Lookup::Ready(hits),
            Lookup::Ready(Value::Index(_)) => unreachable!("ICE: a search slot holds an index"),
            Lookup::Pending => Lookup::Pending,
            Lookup::Unavailable => Lookup::Unavailable,
        }
    }

    /// Whether a fetch is running (the server decides from what its lookups answered, #5125).
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.lock().values().any(|s| s.fetching)
    }

    /// `lookup()` again until it is no longer pending, for at most `limit` (completion waits a
    /// little for data already on its way: editors do not ask again by themselves).
    pub fn settle<T>(&self, limit: Duration, lookup: impl Fn() -> Lookup<T>) -> Lookup<T> {
        let deadline = Instant::now() + limit;
        loop {
            let answer = lookup();
            if !matches!(answer, Lookup::Pending) || Instant::now() >= deadline {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Slot>> {
        self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The cached value of `key`, starting `fetch` in the background when there is none or it
    /// is stale.
    fn get(
        &self,
        key: Key,
        fetch: impl FnOnce() -> Result<Value, String> + Send + 'static,
    ) -> Lookup<Value> {
        let mut slots = self.lock();
        let running = slots.values().filter(|s| s.fetching).count();
        let slot = slots.entry(key.clone()).or_default();
        let stale = slot
            .value
            .as_ref()
            .is_none_or(|(_, at)| at.elapsed() > FRESH);
        if stale && !slot.fetching && running < MAX_FETCHES {
            // Tests: the fetch finishes before the lookup that started it returns, which still
            // answers "not yet", as when a fetch thread finishes at once (tests/manifest_registry.rs
            // `source::finishes_at_once`).
            #[cfg(test)]
            if source::finishes_at_once(key.registry()) {
                let value = fetch().map_err(|_| ());
                slot.value = Some((value, Instant::now()));
                return Lookup::Pending;
            }
            slot.fetching = true;
            let slots = self.slots.clone();
            let spawned = std::thread::Builder::new()
                .name("velt-lsp-registry".into())
                .spawn(move || {
                    // A panicking fetch must still end the fetch (else the key stays pending and
                    // the server keeps re-checking).
                    let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(fetch))
                        .map_err(|_| ())
                        .and_then(|r| r.map_err(|_| ()));
                    let mut slots = slots.lock().unwrap_or_else(|e| e.into_inner());
                    let slot = slots.entry(key).or_default();
                    slot.value = Some((value, Instant::now()));
                    slot.fetching = false;
                });
            if spawned.is_err() {
                slot.fetching = false;
                slot.value = Some((Err(()), Instant::now()));
            }
        }
        match &slot.value {
            Some((Ok(v), _)) => Lookup::Ready(v.clone()),
            Some((Err(()), _)) if !slot.fetching => Lookup::Unavailable,
            _ => Lookup::Pending,
        }
    }
}

/// The registry a manifest's dependencies come from, as `velt install` picks it
/// ([`vpm::locations`]): `$VELT_REGISTRY` set to a URL, else its `registry` field, else
/// `$VELT_REGISTRY`'s directory, else the public registry. `None` when no registry can be
/// located, and when the manifest names a plain `http://` registry on another machine: opening a
/// checkout must not make the editor talk to hosts it names (an internal network address, say)
/// unless the connection is TLS or stays on this machine. `velt install` still uses such a
/// registry. A member of a workspace (the manifest is in `dir`) uses the workspace's `registry`,
/// as every `velt` command does; `None` while that workspace's
/// file can't be read.
pub fn locations_for(manifest_text: &str, dir: Option<&Path>) -> Option<Locations> {
    registry_for(env_locations()?, manifest_text, dir)
}

/// The registry the environment names ([`Locations::from_env`]).
#[cfg(not(test))]
fn env_locations() -> Option<Locations> {
    Locations::from_env().ok()
}

/// Unit tests never ask the public registry: without a `registry` field a manifest's
/// dependencies come from a local directory registry that has no packages.
#[cfg(test)]
fn env_locations() -> Option<Locations> {
    let home = std::env::temp_dir().join(format!("velt_lsp_home_{}", std::process::id()));
    Some(Locations::under(&home))
}

/// Where the package `name` is asked for; `None` when that is a registry the editor doesn't ask
/// ([`registry_for`]): its name is then sent to no other registry.
fn source_of(loc: &Locations, name: &str) -> Option<Locations> {
    let own = loc.own_registry(name);
    if own.is_some_and(|url| !vpm::url_host::is_tls_or_loopback(url)) {
        return None;
    }
    Some(loc.for_name(name))
}

fn registry_for(mut loc: Locations, manifest_text: &str, dir: Option<&Path>) -> Option<Locations> {
    // A workspace file that can't be read (mid-edit, say) gives no registry data at all: it may
    // name a private registry, and `velt` commands refuse it too.
    let workspace = match dir.map(vpm::workspace::listing) {
        Some(Err(_)) => return None,
        Some(Ok(ws)) => ws,
        None => None,
    };
    let own = vpm::manifest::ide::registry::top_level_strings(manifest_text, "registries");
    loc.registries = match &workspace {
        // A mistake (a member has none) that `velt` commands refuse too: no name goes anywhere.
        Some(_) if !own.is_empty() => return None,
        Some(ws) => ws.registries.clone(),
        None => own,
    };
    if loc.remote.is_some() && !loc.remote_is_default {
        return Some(loc); // the user's own $VELT_REGISTRY
    }
    let named = workspace
        .and_then(|ws| ws.registry)
        .or_else(|| vpm::manifest::ide::registry::top_level_string(manifest_text, "registry"))
        .filter(|url| vpm::locations::is_url(url));
    match named {
        Some(url) if !vpm::url_host::is_tls_or_loopback(&url) => None,
        named => Some(loc.with_registry(named.as_deref())),
    }
}

/// Who answers a lookup: the registry, through the `velt` command.
#[cfg(not(test))]
mod source {
    use velt_toolchain::cli::Cli;
    use vpm::registry::{self, Hit, Index};
    use vpm::Locations;

    pub fn index(loc: &Locations, name: &str) -> Result<Option<Index>, String> {
        registry::read_index(&Cli::needed("asking a registry")?, loc, name)
    }

    pub fn search(loc: &Locations, query: &str) -> Result<Vec<Hit>, String> {
        registry::search(&Cli::needed("asking a registry")?, loc, query)
    }
}

#[cfg(test)]
use crate::tests::manifest_registry::source;

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn a_lookup_is_pending_then_ready_and_cached() {
        let tmp = std::env::temp_dir().join(format!("velt_lsp_registry_{}", std::process::id()));
        let loc = Locations::under(&tmp);
        let data = RegistryData::default();
        let mut first = data.index(&loc, "nothing-here");
        let deadline = Instant::now() + Duration::from_secs(10);
        while first == Lookup::Pending && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            first = data.index(&loc, "nothing-here");
        }
        // The local registry directory does not exist: no such package.
        assert_eq!(first, Lookup::Ready(None));
        assert!(!data.busy());
        assert_eq!(data.index(&loc, "nothing-here"), Lookup::Ready(None));
        // A name that is not a package name is never looked up.
        assert_eq!(data.index(&loc, "../x"), Lookup::Unavailable);
    }

    /// A root's packages are asked of its own registry, and of none when the editor doesn't ask
    /// that one: their names never go to another.
    #[test]
    fn a_roots_packages_are_asked_of_its_registry_only() {
        let default = Locations::from_vars("/h".into(), None);
        let text = "export const pkg: Package = { registries: { acme: \"https://a.example\", \
                    corp: \"http://10.0.0.5\", half: \"htt\" }, dependencies: { ";
        let loc = registry_for(default.clone(), text, None).unwrap();
        let asked = |name: &str| source_of(&loc, name).map(|l| l.describe());
        assert_eq!(asked("acme/auth").as_deref(), Some("https://a.example"));
        assert_eq!(asked("json"), Some(default.describe()));
        assert_eq!(asked("corp/x"), None, "plain http to another machine");
        assert_eq!(asked("half/x"), None, "not a URL yet");
        // `$VELT_REGISTRY` doesn't replace it.
        let env = Locations::from_vars("/h".into(), Some("https://env.example".into()));
        let loc = registry_for(env, text, None).unwrap();
        let asked = |name: &str| source_of(&loc, name).map(|l| l.describe());
        assert_eq!(asked("acme").as_deref(), Some("https://a.example"));
        assert_eq!(asked("json").as_deref(), Some("https://env.example"));
        let data = RegistryData::default();
        assert_eq!(data.index(&loc, "corp/x"), Lookup::Unavailable);
        assert_eq!(data.search(&loc, "corp/x"), Lookup::Unavailable);
        assert!(!data.busy());
    }

    #[test]
    fn a_manifests_registry_is_asked_over_tls_or_on_this_machine_only() {
        let local = Locations::under(Path::new("/h"));
        let with = |url: &str| format!("export const pkg: Package = {{ registry: \"{url}\" }};");
        let remote = |text: &str| registry_for(local.clone(), text, None).map(|l| l.remote);
        assert_eq!(
            remote(&with("https://r.example")),
            Some(Some("https://r.example".into()))
        );
        assert_eq!(
            remote(&with("http://127.0.0.1:8091")),
            Some(Some("http://127.0.0.1:8091".into()))
        );
        assert_eq!(
            remote(&with("http://10.0.0.5")),
            None,
            "plain http to another machine"
        );
        assert_eq!(
            remote("export const pkg: Package = {};"),
            Some(None),
            "the local registry"
        );
        // Without a `registry` field: the public registry (or `$VELT_REGISTRY`'s directory).
        let default = Locations::from_vars("/h".into(), None);
        assert_eq!(
            registry_for(default.clone(), "export const pkg: Package = {};", None).unwrap(),
            default
        );
        assert_eq!(
            registry_for(default, &with("https://r.example"), None)
                .unwrap()
                .remote
                .as_deref(),
            Some("https://r.example")
        );
        // `$VELT_REGISTRY` set to a URL is the user's choice and always wins.
        let mut env = local.clone();
        env.remote = Some("http://10.0.0.5".into());
        assert_eq!(
            registry_for(env, &with("https://r.example"), None)
                .unwrap()
                .remote
                .as_deref(),
            Some("http://10.0.0.5")
        );
    }

    #[test]
    fn a_workspace_member_asks_the_workspaces_registry() {
        let tmp = std::env::temp_dir().join(format!("velt_lsp_ws_registry_{}", std::process::id()));
        let member = tmp.join("m");
        std::fs::create_dir_all(&member).unwrap();
        std::fs::write(
            tmp.join(vpm::workspace::WORKSPACE_FILE),
            "export const workspace: Workspace = { members: [\"m\"], registry: \"https://private.example\" };",
        )
        .unwrap();
        let text = "export const pkg: Package = { name: \"m\", version: \"0.1.0\" };";
        std::fs::write(member.join(vpm::manifest::MANIFEST_FILE), text).unwrap();
        let default = Locations::from_vars("/h".into(), None);
        let asked = registry_for(default.clone(), text, Some(&member)).unwrap();
        assert_eq!(asked.remote.as_deref(), Some("https://private.example"));
        // A member that names a root's registry itself is a mistake: nothing is asked.
        let own = "export const pkg: Package = { registries: { acme: \"https://a.example\" } };";
        assert_eq!(registry_for(default.clone(), own, Some(&member)), None);
        // Outside the workspace: the public registry.
        let alone = registry_for(default.clone(), text, Some(&std::env::temp_dir())).unwrap();
        assert_eq!(
            alone.remote.as_deref(),
            Some(vpm::locations::DEFAULT_REGISTRY)
        );
        // A workspace file that doesn't parse (mid-edit): no registry is asked, not the default.
        std::fs::write(
            tmp.join(vpm::workspace::WORKSPACE_FILE),
            "export const workspace: Workspace = { members: [\"m\"], registry: ",
        )
        .unwrap();
        assert_eq!(registry_for(default, text, Some(&member)), None);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn a_panicking_fetch_ends_as_unavailable() {
        let data = RegistryData::default();
        let key = Key::Search {
            registry: "test".into(),
            query: "boom".into(),
        };
        let fetch = || -> Result<Value, String> { panic!("a broken registry answer") };
        let mut answer = data.get(key.clone(), fetch);
        let deadline = Instant::now() + Duration::from_secs(10);
        while matches!(answer, Lookup::Pending) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            answer = data.get(key.clone(), || unreachable!("one fetch per key"));
        }
        assert!(matches!(answer, Lookup::Unavailable));
        assert!(!data.busy(), "the server must stop re-checking");
    }
}
