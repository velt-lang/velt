//! The installed package graph handed to the compiler: for every package (root, path deps, cached
//! registry deps) its root directory and the directories of its direct dependencies. The module
//! loader asks it "which directory is dependency `name` of the package containing this file?".

use std::collections::BTreeMap;
use std::ops::Bound;
use std::path::{Path, PathBuf};

/// One package in the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphPackage {
    /// Package name.
    pub name: String,
    /// Package root directory (contains package.velt).
    pub root: PathBuf,
    /// Dependency name → that dependency's package root.
    pub dependencies: BTreeMap<String, PathBuf>,
    /// The package's `paths` import aliases (`crate::paths`).
    pub paths: BTreeMap<String, String>,
    /// The package's conditional imports (`crate::imports`).
    pub imports: crate::imports::ImportMap,
    /// The JavaScript of the host modules the package provides (`crate::host_modules`).
    pub host_modules: crate::host_modules::HostModules,
    /// The package's `host` object: it is a host package (`crate::host`).
    pub host: Option<crate::host::HostConfig>,
    /// Where the package's C libraries built from `sources` come from for the build target
    /// (when the install had one).
    pub c_bundle: Option<CBundle>,
    /// The package's C libraries (`native.c`), by the name its `declare c("<library>")`
    /// functions give.
    pub c_libraries: BTreeMap<String, crate::manifest::CLibraryConfig>,
    /// The package has native code (`crate::manifest::Manifest::has_native_code`): only such a
    /// package may declare C functions.
    pub has_native_code: bool,
    /// Fetched from a registry or a git repository, not the program's own or a path dependency:
    /// its C declarations were checked against its headers where it was published.
    pub fetched: bool,
    /// Fetched from a git repository: the commit's whole tree is here, its C headers too, where
    /// a registry archive doesn't ship them.
    pub checkout: bool,
    /// The package's name and version are among those tested in std's unit (`crate::with_std`,
    /// [`PackageGraph::stored`]).
    pub tested_with_std: bool,
    /// The package's `jsx.importSource`, as written.
    pub jsx_import_source: Option<String>,
    /// The package's `define` (name → literal source); the root package's apply to the build.
    pub define: BTreeMap<String, String>,
    /// The package's `workers` (#5224); the root package's apply to the build.
    pub workers: Option<crate::manifest::WorkersConfig>,
    /// The package's `nativeThreads` (library → pool size); the root package's apply to the build.
    pub native_threads: BTreeMap<String, u32>,
    /// npm packages its git dependencies provide (`packages/vpm/src/npm/provided.velt`): package name → its
    /// directory in the checkout. Its imports of them resolve there, before `node_modules`.
    pub npm: BTreeMap<String, PathBuf>,
    /// `root`, canonicalized, for matching importing files.
    key: PathBuf,
}

/// Where a package's C libraries built from `sources` come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CBundle {
    /// A published bundle, verified against the lockfile.
    Prebuilt(Box<crate::native::NativeLib>),
    /// Built from the package's sources into this directory when a program links them: a check,
    /// an editor or a program that doesn't call them never runs zig.
    FromSource(PathBuf),
}

/// Two packages with one module path: the module of `outer` in `file` is at the name of `inner`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub outer: String,
    pub inner: String,
    pub file: PathBuf,
}

/// All packages of one build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageGraph {
    packages: Vec<GraphPackage>,
    /// The root package's canonical directory and its `allowNative`: the packages whose native
    /// code the program allows (`None`: a graph without a root package, such as a workspace's).
    /// The directory, as a root's name is no secret: anything can be named like it.
    allow_native: Option<(PathBuf, Vec<String>)>,
    /// The fetched trees (git, url) of the graph's packages, for [`PackageGraph::verify_fetched`].
    fetched: Vec<crate::tree_stamp::Fetched>,
}

/// Canonical form of `p`; for a path that does not exist (yet), its deepest existing ancestor is
/// canonicalized so the result still compares with canonical roots (`\\?\` prefixes on Windows).
fn canonical(p: &Path) -> PathBuf {
    let abs = crate::relpath::absolute(p);
    for ancestor in abs.ancestors() {
        if let Ok(base) = crate::steady::canonicalize(ancestor) {
            let rest = abs
                .strip_prefix(ancestor)
                .expect("ICE: ancestor is a prefix");
            return if rest.as_os_str().is_empty() {
                base
            } else {
                base.join(rest)
            };
        }
    }
    abs
}

/// Whether `file`, under the package root `root` (both canonical), is in another package below
/// it: under a `node_modules`, or under a directory with its own `package.json` or package.velt.
/// A directory with a package.velt that is a package of the graph is the innermost root, so it
/// never comes up here.
fn past_package_boundary(root: &Path, file: &Path) -> bool {
    let Ok(below) = file.strip_prefix(root) else {
        return true;
    };
    let mut dir = root.to_path_buf();
    for part in below.parent().into_iter().flatten() {
        dir.push(part);
        if part == "node_modules"
            || dir.join("package.json").is_file()
            || dir.join(crate::manifest::MANIFEST_FILE).is_file()
        {
            return true;
        }
    }
    false
}

impl PackageGraph {
    /// Record the graph's fetched trees (`crate::record`).
    pub(crate) fn set_fetched(&mut self, fetched: Vec<crate::tree_stamp::Fetched>) {
        self.fetched = fetched;
    }

    /// `Err` unless every fetched tree of the graph still has its locked checksum, each file's
    /// metadata compared: what a build runs once it is no longer a no-op, before it compiles
    /// (`crate::tree_stamp`). A no-op build needs none of it.
    pub fn verify_fetched(&self) -> Result<(), String> {
        self.fetched
            .iter()
            .try_for_each(crate::tree_stamp::Fetched::verify)
    }

    /// Add a package (roots are matched against importing files by longest prefix); returns it
    /// so the caller can set its [`GraphPackage::paths`].
    pub fn add(
        &mut self,
        name: &str,
        root: &Path,
        dependencies: BTreeMap<String, PathBuf>,
    ) -> &mut GraphPackage {
        let key = canonical(root);
        self.packages.push(GraphPackage {
            name: name.to_string(),
            root: root.to_path_buf(),
            dependencies,
            paths: BTreeMap::new(),
            imports: BTreeMap::new(),
            host_modules: BTreeMap::new(),
            host: None,
            c_bundle: None,
            c_libraries: BTreeMap::new(),
            has_native_code: false,
            fetched: false,
            checkout: false,
            tested_with_std: false,
            jsx_import_source: None,
            define: BTreeMap::new(),
            workers: None,
            native_threads: BTreeMap::new(),
            npm: BTreeMap::new(),
            key,
        });
        self.packages.last_mut().expect("ICE: just pushed")
    }

    /// Record the root package's directory and its `allowNative` list.
    pub fn set_allow_native(&mut self, root: &Path, allowed: &[String]) {
        self.allow_native = Some((canonical(root), allowed.to_vec()));
    }

    /// Whether the program allows `package`'s native code: the root package's own (the package
    /// in the root's directory, whatever others are called), and those the root lists in
    /// `allowNative`. A graph without a root allows all (its members are checked when each is
    /// built).
    pub fn allows_native(&self, package: &GraphPackage) -> bool {
        match &self.allow_native {
            Some((root, allowed)) => package.key == *root || allowed.contains(&package.name),
            None => true,
        }
    }

    /// The module path (absolute, no `.velt` extension) that a `paths` alias of the package
    /// containing `importer` maps `spec` to.
    pub fn path_alias(&self, importer: &Path, spec: &str) -> Option<PathBuf> {
        let package = self.enclosing_package(importer)?;
        let module = crate::paths::resolve(&package.paths, spec)?;
        Some(package.root.join(module))
    }

    /// The package containing `importer` (the innermost one): its name, root and conditional
    /// imports (`crate::imports`, empty when it has none).
    pub fn imports_of(&self, importer: &Path) -> Option<(&str, &Path, &crate::imports::ImportMap)> {
        let package = self.enclosing_package(importer)?;
        Some((&package.name, &package.root, &package.imports))
    }

    /// The `jsx.importSource` of the package containing `importer`, as a specifier `importer`
    /// can import from: a relative source (`./ui`) is relative to the package root, so it is
    /// re-expressed relative to `importer`'s directory.
    pub fn jsx_import_source(&self, importer: &Path) -> Option<String> {
        let package = self.enclosing_package(importer)?;
        let source = package.jsx_import_source.as_ref()?;
        if !source.starts_with("./") && !source.starts_with("../") {
            return Some(source.clone());
        }
        let dir = canonical(importer).parent()?.to_path_buf();
        let rel = crate::relpath::relative(&package.key.join(source), &dir);
        Some(if rel.starts_with("..") {
            rel
        } else {
            format!("./{rel}")
        })
    }

    /// The build-time constants of the build: the root package's (the first added) `define`.
    pub fn defines(&self) -> BTreeMap<String, String> {
        self.packages
            .first()
            .map(|p| p.define.clone())
            .unwrap_or_default()
    }

    /// Where the state of the program's own modules lives once a value is installed on the
    /// workers: the root package's (the first added) `workers`, and its root directory.
    pub fn workers(&self) -> Option<(&Path, &crate::manifest::WorkersConfig)> {
        let p = self.packages.first()?;
        Some((p.root.as_path(), p.workers.as_ref()?))
    }

    /// The most threads each C library's pool runs as the build's manifests set it, by library
    /// name (what `nativeThreads(lib)` folds to, docs/internals/design/c-ffi.md "Async calls"): the
    /// root package's `nativeThreads`, else a package's `native.c.<lib>.threads`. Pools are
    /// keyed by library name, so packages that give one library different sizes need the
    /// root's to decide; a root entry that names no package's C library is a mistake too.
    pub fn native_threads(&self) -> Result<BTreeMap<String, u32>, String> {
        let root = self.packages.first().map(|p| &p.native_threads);
        let mut sizes: BTreeMap<String, (u32, &str)> = BTreeMap::new();
        for p in &self.packages {
            for (lib, config) in &p.c_libraries {
                let Some(n) = config.threads else { continue };
                match sizes.get(lib.as_str()) {
                    Some(&(m, other)) if m != n && !root.is_some_and(|r| r.contains_key(lib)) => {
                        let at = manifest_key(&p.root, "native", "threads");
                        return Err(format!(
                            "{at}: packages `{other}` and `{}` give C library `{lib}` pools of {m} and \
                             {n} threads: its pool is one, so set `nativeThreads: {{ {lib}: <n> }}` \
                             in the root package",
                            p.name
                        ));
                    }
                    Some(_) => {}
                    None => {
                        sizes.insert(lib.clone(), (n, &p.name));
                    }
                }
            }
        }
        let mut out: BTreeMap<String, u32> =
            (sizes.into_iter()).map(|(l, (n, _))| (l, n)).collect();
        for (lib, &n) in root.into_iter().flatten() {
            if !(self.packages.iter()).any(|p| p.c_libraries.contains_key(lib)) {
                let at = manifest_key(&self.packages[0].root, "nativeThreads", lib);
                return Err(format!(
                    "{at}: `nativeThreads` sets the pool of `{lib}`, which no package's `native.c` \
                     names"
                ));
            }
            out.insert(lib.clone(), n);
        }
        Ok(out)
    }

    /// The names of the packages that may be checked with std, in its unit, before the program: the
    /// official ones (`velt/…`, a root only we publish under) in the version that was tested so
    /// (`crate::with_std`), from the package store (their files stay as the lock has them), whose
    /// dependencies all are such packages. A git checkout is named by whoever wrote it, so it is
    /// none; neither is a workspace member, a path dependency, a link, or what depends on one. Told
    /// by the graph alone, before a file is loaded. A name two packages have is left out.
    pub fn stored(&self) -> std::collections::BTreeSet<String> {
        let mut is: Vec<bool> = (self.packages.iter())
            .map(|p| p.tested_with_std && p.fetched && !p.checkout && p.name.starts_with("velt/"))
            .collect();
        let at = |root: &Path| {
            (self.packages.iter()).position(|p| p.root == root || p.key == canonical(root))
        };
        let needs: Vec<Vec<Option<usize>>> = (self.packages.iter())
            .map(|p| p.dependencies.values().map(|root| at(root)).collect())
            .collect();
        loop {
            let before = is.clone();
            for (i, needs) in needs.iter().enumerate() {
                is[i] &= needs.iter().all(|n| n.is_some_and(|n| before[n]));
            }
            if is == before {
                break;
            }
        }
        let named = |name: &str| self.packages.iter().filter(|p| p.name == name).count();
        (self.packages.iter().zip(is))
            .filter(|(p, is)| *is && named(&p.name) == 1)
            .map(|(p, _)| p.name.clone())
            .collect()
    }

    /// All packages, in insertion order (root package first when built by [`crate::record`]).
    pub fn packages(&self) -> &[GraphPackage] {
        &self.packages
    }

    /// The package `file` is code of, which decides what the file may do (native code, `unsafe`
    /// code, the raw FFI API): the innermost package whose root contains it, unless the file is
    /// in another package below that root. An npm package under a package's directory isn't in
    /// the graph, and takes nothing from the package around it.
    pub fn package_of(&self, file: &Path) -> Option<&GraphPackage> {
        let file = canonical(file);
        let past = |p: &&GraphPackage| match file.parent() {
            Some(dir) => {
                let ask = || past_package_boundary(&p.key, &file);
                crate::steady::past_boundary(&p.key, dir, ask)
            }
            None => past_package_boundary(&p.key, &file),
        };
        self.innermost(&file).filter(|p| !past(p))
    }

    /// The innermost package whose root contains `file`, npm packages below it included: where
    /// an import in the file resolves from, and which package an editor shows it in. For what
    /// the file may do, use [`Self::package_of`].
    pub fn enclosing_package(&self, file: &Path) -> Option<&GraphPackage> {
        self.innermost(&canonical(file))
    }

    fn innermost(&self, canonical_file: &Path) -> Option<&GraphPackage> {
        self.packages
            .iter()
            .filter(|p| canonical_file.starts_with(&p.key))
            .max_by_key(|p| p.key.components().count())
    }

    /// The directory of npm package `name` that a git dependency of the package containing
    /// `importer` provides, if one does.
    pub fn npm_package(&self, importer: &Path, name: &str) -> Option<PathBuf> {
        self.enclosing_package(importer)?.npm.get(name).cloned()
    }

    /// The dependency of the package containing `importer` that the import `spec` is of: the one
    /// with the longest name that is `spec` or its first segments.
    pub fn declared(&self, importer: &Path, spec: &str) -> Option<String> {
        // Most imports of `velt/…` are std's: ask for the importer's package, which reads the disk,
        // only when some package has a dependency under the same root.
        let root = crate::manifest::root_of(spec);
        let under = |p: &GraphPackage| {
            let from = (Bound::Included(root), Bound::Unbounded);
            let first = p.dependencies.range::<str, _>(from).next();
            first.is_some_and(|(name, _)| name.starts_with(root))
        };
        if !self.packages.iter().any(under) {
            return None;
        }
        let package = self.enclosing_package(importer)?;
        crate::manifest::prefixes(spec)
            .find(|name| package.dependencies.contains_key(*name))
            .map(str::to_string)
    }

    /// The clash of the dependency `name` of `importer`'s package with another package of the graph:
    /// one's name continues the other's where the other has a module. The root package is left out:
    /// nothing imports it by its name.
    pub fn clash(&self, importer: &Path, name: &str) -> Option<Clash> {
        let root = self.dependency_root(importer, name).ok()?;
        let continues = |inner: &str, outer: &str| {
            (inner.strip_prefix(outer)).is_some_and(|rest| rest.starts_with('/'))
        };
        self.packages.iter().skip(1).find_map(|other| {
            let (outer, outer_root, inner) = if continues(name, &other.name) {
                (other.name.as_str(), &other.root, name)
            } else if continues(&other.name, name) {
                (name, &root, other.name.as_str())
            } else {
                return None;
            };
            let module = &inner[outer.len() + 1..];
            let src = outer_root.join(crate::manifest::SRC_DIR);
            let file = (crate::sources::source_files(module).into_iter())
                .map(|f| src.join(f))
                .find(|f| crate::probe::is_file(f))
                .or_else(|| crate::sources::first_source_below(&src.join(module)))?;
            Some(Clash {
                outer: outer.to_string(),
                inner: inner.to_string(),
                file,
            })
        })
    }

    /// Root directory of dependency `name` as seen from the package containing `importer`.
    pub fn dependency_root(&self, importer: &Path, name: &str) -> Result<PathBuf, String> {
        self.enclosing_package(importer)
            .and_then(|p| p.dependencies.get(name))
            .cloned()
            .ok_or_else(|| not_provided(name))
    }
}

/// The error for the import `spec`, which no dependency of the importing package provides and no
/// npm package either.
pub fn not_provided(spec: &str) -> String {
    if let Some(official) = crate::manifest::official_package(spec) {
        return format!("`{official}` is a separate package: run `velt add {official}`");
    }
    if let Some((scope, rest)) = crate::manifest::split_scoped(spec) {
        let name = format!("@{scope}/{}", rest.split('/').next().unwrap_or(rest));
        return format!(
            "package `{name}` is not a dependency, and no npm package of that name was found (add it to `dependencies` with a `path`, or install it into `node_modules`)"
        );
    }
    let Some((npm, _)) = spec.split_once('/') else {
        return format!(
            "package `{spec}` is not a dependency, and no npm package of that name was found (add it with `velt add {spec}`, or install it into `node_modules`)"
        );
    };
    format!(
        "no dependency has the module `{spec}`, and no npm package `{npm}` was found (add the package it is in with `velt add`, or install it into `node_modules`)"
    )
}

/// Where `key` is in package `root`'s package.velt, the first time after `after`: `<path>:<line>:<col>`
/// for an error (the graph keeps no positions of the manifests it was read from); the path alone
/// when the text doesn't have it.
fn manifest_key(root: &Path, after: &str, key: &str) -> String {
    let file = root.join(crate::manifest::MANIFEST_FILE);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let at = (text.find(after)).and_then(|a| {
        text[a + after.len()..]
            .find(key)
            .map(|k| a + after.len() + k)
    });
    match at {
        Some(at) => {
            let before = &text[..at];
            let line = before.matches('\n').count() + 1;
            let col = before[before.rfind('\n').map_or(0, |n| n + 1)..]
                .chars()
                .count()
                + 1;
            format!("{}:{line}:{col}", file.display())
        }
        None => file.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A graph of `app` (its `nativeThreads`) and `a` and `b`, each with a C library `lib` of
    /// `threads` (or none).
    fn sized(root: &[(&str, u32)], a: Option<u32>, b: Option<u32>) -> PackageGraph {
        let tmp = std::env::temp_dir();
        let mut g = PackageGraph::default();
        let app = g.add("app", &tmp.join("sized-app"), BTreeMap::new());
        app.native_threads = (root.iter()).map(|(l, n)| (l.to_string(), *n)).collect();
        for (name, threads) in [("a", a), ("b", b)] {
            let p = g.add(name, &tmp.join(format!("sized-{name}")), BTreeMap::new());
            let lib = crate::manifest::CLibraryConfig {
                threads,
                ..Default::default()
            };
            p.c_libraries.insert("lib".into(), lib);
        }
        g
    }

    /// Only fetched packages whose dependencies all are such ones: not a path dependency, not what
    /// depends on one (through another too), nor one of a dependency the graph doesn't have.
    /// Fetched packages that depend on each other are.
    #[test]
    fn stored_packages_have_no_part_that_can_be_edited() {
        let mixed = stored(&[
            ("app", false, &["velt/a", "velt/uses-local", "velt/far"]),
            ("velt/a", true, &["velt/b"]),
            ("velt/b", true, &["velt/a"]),
            ("velt/local", false, &["velt/a"]),
            ("velt/uses-local", true, &["velt/local"]),
            ("velt/far", true, &["velt/uses-local"]),
            ("velt/lost", true, &["velt/not-there"]),
        ]);
        assert_eq!(mixed, ["velt/a", "velt/b"]);
        assert_eq!(
            stored(&[("app", false, &["velt/a"]), ("velt/a", true, &[])]),
            ["velt/a"]
        );
        assert!(stored(&[("app", false, &[])]).is_empty());
    }

    /// None of another root, nor a git checkout named like ours, and one of ours that isn't tested, or
    /// that depends on one that isn't, stays out.
    #[test]
    fn only_official_packages_that_were_tested_are_checked_with_std() {
        let others = stored(&[
            ("app", false, &["acme/velt", "velts/a", "http", "velt/a"]),
            ("acme/velt", true, &[]),
            ("velts/a", true, &[]),
            ("http", true, &[]),
            ("velt/uses-other", true, &["http"]),
            ("velt/a", true, &[]),
        ]);
        assert_eq!(others, ["velt/a"]);
        let mut g = marked(&[
            ("velt/a", true, &[]),
            ("velt/b", true, &["velt/a"]),
            ("velt/c", true, &[]),
            ("velt/d", true, &[]),
        ]);
        g.packages[0].tested_with_std = false;
        g.packages[3].checkout = true;
        assert_eq!(g.stored().into_iter().collect::<Vec<_>>(), ["velt/c"]);
    }

    /// A path dependency with a listed name and version is checked with the program: its files can
    /// be edited, and anybody can call one so. So is the same from a git repository.
    #[test]
    fn a_path_package_named_as_a_listed_one_stays_out() {
        let tmp = tempfile::tempdir().unwrap();
        let (app, server) = (tmp.path().join("app"), tmp.path().join("server"));
        let write = |dir: &Path, fields: &str| {
            std::fs::create_dir_all(dir).unwrap();
            let text = format!("export const pkg: Package = {{ {fields} }};\n");
            std::fs::write(dir.join(crate::manifest::MANIFEST_FILE), text).unwrap();
        };
        let listed = "name: \"velt/net/http/server\", version: \"0.1.0\"";
        write(&server, listed);
        let needs = "dependencies: { \"velt/net/http/server\": { path: \"../server\" } }";
        write(&app, &format!("name: \"app\", version: \"1.0.0\", {needs}"));
        let mut g = crate::local::graph(&app, None).unwrap();
        let at = (g.packages.iter()).position(|p| p.name == "velt/net/http/server");
        let at = at.expect("the package is in the graph");
        assert!(g.packages[at].tested_with_std && g.stored().is_empty());
        (g.packages[at].fetched, g.packages[at].checkout) = (true, true);
        assert!(g.stored().is_empty());
        // From a registry it is the package that was tested.
        g.packages[at].checkout = false;
        assert_eq!(g.stored().len(), 1);
    }

    /// A graph of packages that all count as tested: name, fetched, dependencies.
    fn marked(packages: &[(&str, bool, &[&str])]) -> PackageGraph {
        let root =
            |name: &str| std::env::temp_dir().join(format!("stored-{}", name.replace('/', ".")));
        let mut g = PackageGraph::default();
        for (name, fetched, needs) in packages {
            let needs = needs.iter().map(|n| (n.to_string(), root(n))).collect();
            let p = g.add(name, &root(name), needs);
            (p.fetched, p.tested_with_std) = (*fetched, true);
        }
        g
    }

    fn stored(packages: &[(&str, bool, &[&str])]) -> Vec<String> {
        marked(packages).stored().into_iter().collect()
    }

    /// The root's `nativeThreads` over the packages' `threads`; two packages giving one library
    /// different sizes need the root to decide; a root entry for no library is an error.
    #[test]
    fn native_threads_take_the_root_s_over_the_packages_own() {
        let sizes = |g: PackageGraph| {
            g.native_threads()
                .map(|m| m.into_iter().collect::<Vec<_>>())
        };
        assert_eq!(sizes(sized(&[], None, None)), Ok(vec![]));
        assert_eq!(
            sizes(sized(&[], Some(3), None)),
            Ok(vec![("lib".into(), 3)])
        );
        assert_eq!(
            sizes(sized(&[], Some(3), Some(3))),
            Ok(vec![("lib".into(), 3)])
        );
        let both = sizes(sized(&[], Some(3), Some(5))).unwrap_err();
        assert!(
            both.contains("`a` and `b`") && both.contains("nativeThreads"),
            "{both}"
        );
        assert_eq!(
            sizes(sized(&[("lib", 2)], Some(3), Some(5))),
            Ok(vec![("lib".into(), 2)])
        );
        assert_eq!(
            sizes(sized(&[("lib", 2)], None, None)),
            Ok(vec![("lib".into(), 2)])
        );
        let stray = sizes(sized(&[("nolib", 2)], Some(3), None)).unwrap_err();
        assert!(stray.contains("`nolib`"), "{stray}");
    }

    /// A root `nativeThreads` entry for no library is reported at its key in the root's
    /// package.velt, by line and column, in one line.
    #[test]
    fn a_stray_native_threads_entry_names_its_line_and_column() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let manifest = "{\n  name: \"app\",\n  nativeThreads: { nolib: 2 },\n}\n";
        std::fs::write(app.join(crate::manifest::MANIFEST_FILE), manifest).unwrap();
        let mut g = PackageGraph::default();
        let root = g.add("app", &app, BTreeMap::new());
        root.native_threads = BTreeMap::from([("nolib".to_string(), 2)]);
        let a = g.add("a", &tmp.path().join("a"), BTreeMap::new());
        (a.c_libraries).insert("lib".into(), Default::default());
        let err = g.native_threads().unwrap_err();
        assert!(
            err.ends_with(
                "package.velt:3:20: `nativeThreads` sets the pool of `nolib`, which no package's \
                 `native.c` names"
            ),
            "{err}"
        );
    }

    #[test]
    fn finds_dependencies_of_innermost_package() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        let nested = app.join("libs/inner");
        std::fs::create_dir_all(nested.join("src")).unwrap();
        std::fs::create_dir_all(app.join("src")).unwrap();
        let mut g = PackageGraph::default();
        g.add(
            "app",
            &app,
            BTreeMap::from([("inner".to_string(), nested.clone())]),
        );
        g.add("inner", &nested, BTreeMap::new());

        assert_eq!(
            g.dependency_root(&app.join("src/main.velt"), "inner")
                .unwrap(),
            nested
        );
        let err = g
            .dependency_root(&nested.join("src/lib.velt"), "inner")
            .unwrap_err();
        assert_eq!(
            err,
            "package `inner` is not a dependency, and no npm package of that name was found (add it with `velt add inner`, or install it into `node_modules`)"
        );
        assert!(g
            .dependency_root(&tmp.path().join("elsewhere.velt"), "inner")
            .is_err());
        assert_eq!(
            g.package_of(&nested.join("src/lib.velt")).unwrap().name,
            "inner"
        );
    }

    /// The longest name that is the import or its first segments, of the importer's own package.
    #[test]
    fn an_import_is_of_the_dependency_with_the_longest_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = |name: &str| tmp.path().join(name.replace('/', "."));
        let deps = |names: &[&str]| {
            (names.iter())
                .map(|n| (n.to_string(), dir(n)))
                .collect::<BTreeMap<_, _>>()
        };
        let mut g = PackageGraph::default();
        g.add("app", &dir("app"), deps(&["acme", "acme/auth", "velt/web"]));
        g.add("acme", &dir("acme"), deps(&[]));
        g.add("acme/auth", &dir("acme/auth"), deps(&["acme/auth/keys"]));
        let main = dir("app").join("src/main.velt");
        let declared = |spec: &str| g.declared(&main, spec);
        for (spec, name) in [
            ("acme", "acme"),
            ("acme/auth", "acme/auth"),
            ("acme/auth/keys", "acme/auth"),
            ("acme/authors", "acme"),
            ("velt/web/Page", "velt/web"),
        ] {
            assert_eq!(declared(spec).as_deref(), Some(name), "{spec}");
        }
        for spec in ["acmes", "velt/webs", "velt/fs", "json"] {
            assert_eq!(declared(spec), None, "{spec}");
        }
        let auth = dir("acme/auth").join("src/lib.velt");
        let keys = g.declared(&auth, "acme/auth/keys/store");
        assert_eq!(keys.as_deref(), Some("acme/auth/keys"));
        assert_eq!(g.declared(&auth, "acme"), None);
    }

    /// A module at another package's name, whichever of the two is imported and whoever depends on
    /// the other; the root package's own modules don't count.
    #[test]
    fn a_module_at_the_name_of_a_package_clashes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = |name: &str| tmp.path().join(name.replace('/', "."));
        let write = |package: &str, file: &str| {
            let path = dir(package).join("src").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let graph = |root: &str| {
            let mut g = PackageGraph::default();
            let both = ["acme", "acme/auth"].map(|n| (n.to_string(), dir(n)));
            g.add(root, &dir("app"), BTreeMap::from(both));
            g.add("acme", &dir("acme"), BTreeMap::new());
            g.add("acme/auth", &dir("acme/auth"), BTreeMap::new());
            g
        };
        let main = write("app", "main.velt");
        write("acme", "lib.velt");
        write("acme", "author.velt");
        write("acme", "auth/unit.test.velt");
        write("app", "auth/x.velt");
        for name in ["acme", "acme/auth"] {
            assert_eq!(graph("app").clash(&main, name), None, "{name}");
        }
        for file in ["auth/deep/session.ts", "auth.velt"] {
            let at = write("acme", file);
            for name in ["acme", "acme/auth"] {
                let clash = graph("app").clash(&main, name).expect("a clash");
                assert_eq!(
                    (clash.outer.as_str(), clash.inner.as_str()),
                    ("acme", "acme/auth")
                );
                assert_eq!(clash.file, at);
            }
            std::fs::remove_file(at).unwrap();
        }
    }

    /// The three shapes of an npm package below a package's root, and what stays the package's.
    #[test]
    fn a_package_s_code_stops_at_an_npm_package() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("good");
        let write = |rel: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        write("package.json");
        let own = write("src/lib.velt");
        let installed = write("node_modules/x/src/index.ts");
        let bare = write("node_modules/y.ts");
        write("js/package.json");
        let beside = write("js/src/index.ts");
        write("both/package.json");
        write("both/package.velt");
        let both = write("both/index.ts");
        write("sub/package.velt");
        let other = write("sub/index.velt");
        write("listed/package.velt");
        let listed = write("listed/src/lib.velt");
        let mut graph = PackageGraph::default();
        graph.add("good", &root, BTreeMap::new());
        graph.add("listed", &root.join("listed"), BTreeMap::new());
        assert_eq!(graph.package_of(&own).unwrap().name, "good");
        assert_eq!(graph.package_of(&listed).unwrap().name, "listed");
        for file in [&installed, &bare, &beside, &both, &other] {
            assert!(graph.package_of(file).is_none(), "{}", file.display());
            // Imports in those files keep resolving from the package around them.
            assert_eq!(graph.enclosing_package(file).unwrap().name, "good");
        }
    }

    /// A root installed under a `node_modules` is no npm package: only what is below it counts.
    #[test]
    fn a_boundary_above_a_package_s_root_doesn_t_count() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("node_modules/good");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(dir.path().join("package.json"), "{}").unwrap();
        let mut graph = PackageGraph::default();
        graph.add("good", &root, BTreeMap::new());
        assert_eq!(
            graph.package_of(&root.join("src/lib.velt")).unwrap().name,
            "good"
        );
    }

    /// The root is its directory: a package in another directory with the root's name gets
    /// nothing from it.
    #[test]
    fn a_package_named_like_the_root_isn_t_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let (app, evil, listed) = (
            dir.path().join("app"),
            dir.path().join("evil"),
            dir.path().join("listed"),
        );
        let mut graph = PackageGraph::default();
        graph.add("app", &app, BTreeMap::new());
        graph.set_allow_native(&app, &["listed".to_string()]);
        graph.add("app", &evil, BTreeMap::new());
        graph.add("listed", &listed, BTreeMap::new());
        graph.add("other", &dir.path().join("other"), BTreeMap::new());
        let allowed: Vec<bool> = graph
            .packages()
            .iter()
            .map(|p| graph.allows_native(p))
            .collect();
        assert_eq!(allowed, [true, false, true, false]);
    }

    #[test]
    fn jsx_import_source_relative_to_the_package_root() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir_all(app.join("src/pages")).unwrap();
        let mut g = PackageGraph::default();
        g.add("app", &app, BTreeMap::new()).jsx_import_source = Some("./ui".into());
        assert_eq!(
            g.jsx_import_source(&app.join("main.velt")).as_deref(),
            Some("./ui")
        );
        assert_eq!(
            g.jsx_import_source(&app.join("src/pages/home.velt"))
                .as_deref(),
            Some("../../ui")
        );
        g.add("lib", &tmp.path().join("lib"), BTreeMap::new())
            .jsx_import_source = Some("sigx".into());
        assert_eq!(
            g.jsx_import_source(&tmp.path().join("lib/src/lib.velt"))
                .as_deref(),
            Some("sigx")
        );
        assert_eq!(g.jsx_import_source(&tmp.path().join("x.velt")), None);
    }

    #[test]
    fn path_aliases_apply_to_their_own_package() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        let mut g = PackageGraph::default();
        g.add("app", &app, BTreeMap::new()).paths =
            BTreeMap::from([("@app/*".to_string(), "src/*".to_string())]);
        assert_eq!(
            g.path_alias(&app.join("src/main.velt"), "@app/util/strings"),
            Some(app.join("src/util/strings"))
        );
        assert_eq!(g.path_alias(&app.join("src/main.velt"), "@other/x"), None);
        assert_eq!(
            g.path_alias(&tmp.path().join("elsewhere.velt"), "@app/x"),
            None
        );
    }
}
