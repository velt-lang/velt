//! The install record: what `velt install` found, in `<package>/target/velt/install-<target>.json`,
//! so that a build opens its packages without resolving them
//! (docs/internals/contracts/install-record.md; `packages/vpm/src/install/record.velt` writes it).
//!
//! [`open`] gives the graph of a record whose inputs are all unchanged. Otherwise it has `velt`
//! install the package first ([`velt_toolchain::cli`]). A record is only a cache: one that can't be read,
//! or names something that is gone, is written again.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use velt_toolchain::cli::Cli;

use crate::graph::{CBundle, GraphPackage, PackageGraph};
use crate::locations::Locations;
use crate::lockfile::{locked_sources, LOCK_FILE};
use crate::manifest::Manifest;
use crate::native::{NativeLib, NativeOrigin};
use crate::tree_stamp::{Fetched, TreeCheck, TreeKind};
use crate::with_std;
use crate::workspace::{self, WorkspaceFile, WORKSPACE_FILE};

/// The format this reads (`RECORD_FORMAT` of record.velt).
const FORMAT: u32 = 5;

/// The commit this compiler was built of ([`set_commit`]).
static COMMIT: OnceLock<&str> = OnceLock::new();

/// This compiler was built of `commit`: a record that a `velt` of another one wrote is written again, as it may
/// find another thing in the same files (the targets a package's C is built for). Said once, at the start.
pub fn set_commit(commit: &'static str) {
    let _ = COMMIT.set(commit);
}

fn commit() -> &'static str {
    COMMIT.get().copied().unwrap_or_default()
}

/// The environment variable that says which `package.local.velt` files count, as the record writes it:
/// `auto` (or unset), `none`, one file, or `held:` with those that `velt dev` started with. `velt`
/// sets it from `--local`.
pub const LOCAL_VAR: &str = "VELT_LOCAL";

/// The environment variable that says which fetched packages' libraries may be built here.
pub const FROM_SOURCE_VAR: &str = "VELT_NATIVE_FROM_SOURCE";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    format: u32,
    velt: String,
    commit: String,
    target: Option<String>,
    registry: String,
    cache: String,
    /// `$VELT_NATIVE_FROM_SOURCE`, "" when it isn't set.
    from_source: String,
    /// Whether `--locked` accepts the lockfile as it is.
    locked: bool,
    workspace: Option<String>,
    members: Vec<String>,
    /// Every file the result depends on, with its SHA-256 ("" for one that wasn't there).
    inputs: BTreeMap<String, String>,
    /// Which local files were asked for ([`LOCAL_VAR`], or `locked`), and whether there is one
    /// ([`Record::is_of_choice`]).
    local_choice: String,
    local_found: bool,
    /// The ones that changed something, and what every command says of them.
    local_files: Vec<String>,
    local_line: Option<String>,
    local_short: Option<String>,
    /// The root's `package.velt` with their fields.
    local_manifest: Option<String>,
    warnings: Vec<String>,
    packages: Vec<Package>,
    trees: Vec<Tree>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Package {
    name: String,
    root: String,
    dependencies: BTreeMap<String, String>,
    npm: BTreeMap<String, String>,
    /// Those of `npm` that only its `devDependencies` provide.
    #[serde(default)]
    dev_npm: Vec<String>,
    fetched: bool,
    checkout: bool,
    prebuilt: Option<String>,
    from_source: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tree {
    kind: TreeKind,
    dir: String,
    checksum: String,
    fetched_at: String,
}

/// What a build needs of its packages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions<'a> {
    /// The target triple to have native libraries for (`None`: none).
    pub target: Option<&'a str>,
    /// Fail when the lockfile would change.
    pub locked: bool,
}

/// The packages of a build.
#[derive(Debug)]
pub struct Opened {
    /// The root package first.
    pub graph: PackageGraph,
    /// What every command tells the user (a yanked version).
    pub warnings: Vec<String>,
    /// What `package.local.velt` files changed.
    pub local: Local,
}

/// What `package.local.velt` files changed in the package that is built.
#[derive(Debug, Default)]
pub struct Local {
    /// The files, the nearest first.
    pub files: Vec<PathBuf>,
    /// What every command says of them, or that `--locked` left one out.
    pub line: Option<String>,
    /// The line with the changes counted where there are many, for a command that isn't told `-v`.
    pub short: Option<String>,
    /// The package's manifest with their fields.
    pub manifest: Option<Manifest>,
}

/// The packages of the package rooted at `root` (absolute), installed by `cli` when the record
/// isn't up to date.
pub fn open(root: &Path, opts: OpenOptions, cli: &Cli) -> Result<Opened, String> {
    let loc = Locations::from_env()?;
    if let Some(opened) = read(root, opts, &loc) {
        return Ok(opened);
    }
    install(root, opts, cli)?;
    read(root, opts, &loc).ok_or_else(|| {
        format!(
            "`{}` installed the packages of `{}` but {} is not up to date (was a file changed meanwhile? try again)",
            cli.path().display(),
            root.display(),
            record_file(root, opts.target).display()
        )
    })
}

/// The packages of the package rooted at `root` (absolute) as they were last installed; `None` when
/// something of them changed or is gone. Writes and fetches nothing.
pub fn installed(root: &Path, opts: OpenOptions) -> Result<Option<Opened>, String> {
    Ok(read(root, opts, &Locations::from_env()?))
}

/// Has `cli` install the package rooted at `root` and write its record.
fn install(root: &Path, opts: OpenOptions, cli: &Cli) -> Result<(), String> {
    let mut args: Vec<&OsStr> = vec!["install".as_ref()];
    if let Some(target) = opts.target {
        args.extend([OsStr::new("--target"), target.as_ref()]);
    }
    if opts.locked {
        args.push("--locked".as_ref());
    }
    cli.ask(&args, Some(root), &[]).map(drop)
}

fn record_file(root: &Path, target: Option<&str>) -> PathBuf {
    root.join("target")
        .join("velt")
        .join(format!("install-{}.json", target.unwrap_or("none")))
}

/// The record's packages, when it is there and nothing it depends on changed.
fn read(root: &Path, opts: OpenOptions, loc: &Locations) -> Option<Opened> {
    let text = std::fs::read_to_string(record_file(root, opts.target)).ok()?;
    let record: Record = serde_json::from_str(&text).ok()?;
    if !record.is_current(root, opts, loc) {
        return None;
    }
    let fetched: Vec<Fetched> = record.trees.iter().map(|t| t.fetched(loc)).collect();
    if !trees_unchanged(&fetched) {
        return None;
    }
    // The lock is one of the files the record depends on.
    let is_lock = |file: &&String| path(file).file_name().is_some_and(|n| n == LOCK_FILE);
    let lock = record.inputs.keys().find(is_lock);
    let sources = lock.map_or_else(BTreeMap::new, |file| locked_sources(&path(file)));
    let mut graph = PackageGraph::default();
    let merged = match &record.local_manifest {
        Some(text) => Some(Manifest::parse_installed(text).ok()?),
        None => None,
    };
    for (i, package) in record.packages.iter().enumerate() {
        let manifest = match &merged {
            Some(merged) if i == 0 => merged.clone(),
            _ => Manifest::installed_at(&path(&package.root)).ok()?,
        };
        if i == 0 {
            let allowed: Vec<String> = (manifest.allow_native.iter())
                .map(|a| a.name.clone())
                .collect();
            graph.set_allow_native(root, &allowed);
        }
        let added = package.add_to(&mut graph, &manifest)?;
        let own = &manifest.package;
        let source = (sources.get(&package.name)).filter(|_| package.fetched);
        let source = source.map(String::as_str);
        added.with_std = with_std::tested(&own.name, &own.version, source, &record.registry);
        added.other_release = with_std::other_release(&own.name, source);
    }
    graph.set_fetched(fetched);
    if record.local_found {
        graph.set_local_choice(&record.local_choice);
    }
    Some(Opened {
        graph,
        warnings: record.warnings,
        local: Local {
            files: record.local_files.iter().map(|f| path(f)).collect(),
            line: record.local_line,
            short: record.local_short,
            manifest: merged,
        },
    })
}

/// Whether every fetched tree still holds what the lock says, as far as a no-op build looks
/// ([`TreeCheck::Directories`]).
fn trees_unchanged(trees: &[Fetched]) -> bool {
    trees
        .iter()
        .all(|t| t.check(TreeCheck::Directories).is_ok())
}

/// A path of the record, which writes `/` on every system.
fn path(text: &str) -> PathBuf {
    Path::new(text).components().collect()
}

impl Record {
    fn is_current(&self, root: &Path, opts: OpenOptions, loc: &Locations) -> bool {
        self.format == FORMAT
            && self.velt == env!("CARGO_PKG_VERSION")
            && self.commit == commit()
            && self.target.as_deref() == opts.target
            && same_place(&self.registry, &loc.describe())
            && path(&self.cache) == path(&loc.cache.to_string_lossy())
            && self.from_source == from_source_setting()
            && (self.locked || !opts.locked)
            && self.is_of_choice(&local_choice(opts.locked))
            && self.is_of(root)
            && self.in_same_workspace(root)
            && (self.inputs.iter()).all(|(file, hash)| hash_of(&path(file)) == *hash)
    }

    /// Whether an install that is asked for the local files `now` finds what this one did. Where there was
    /// none every choice gives the same, but for one file by its path: that one wasn't looked for.
    fn is_of_choice(&self, now: &str) -> bool {
        self.local_choice == now || (!self.local_found && named_file(now).is_none())
    }

    /// Whether the record is of the package at `root`: a copied directory brings the original's.
    fn is_of(&self, root: &Path) -> bool {
        let Some(recorded) = self.packages.first().map(|p| path(&p.root)) else {
            return false;
        };
        recorded == root
            || matches!((recorded.canonicalize(), root.canonicalize()), (Ok(a), Ok(b)) if a == b)
    }

    /// Whether the package is below the same workspace as before, with the same members: a new
    /// directory that one of its globs matches is a member without any file changing.
    fn in_same_workspace(&self, root: &Path) -> bool {
        let now = workspace::find_root(root);
        if now != self.workspace.as_deref().map(path) {
            return false;
        }
        let Some(ws) = now.filter(|_| !self.members.is_empty()) else {
            return true;
        };
        let Ok(file) = WorkspaceFile::from_path(&ws.join(WORKSPACE_FILE)) else {
            return false;
        };
        let mut members: Vec<PathBuf> = self.members.iter().map(|m| path(m)).collect();
        members.sort();
        workspace::member_dirs(&ws, &file) == members
    }
}

/// The one local file that `choice` asks for by its path ([`LOCAL_VAR`]).
pub fn named_file(choice: &str) -> Option<&Path> {
    let searches = ["", "auto", "none", "locked"].contains(&choice) || choice.starts_with("held:");
    (!searches).then(|| Path::new(choice))
}

/// Makes the path that [`LOCAL_VAR`] names, if it names one, absolute from the current folder, with `/` on
/// every system, for this process and those it starts: an install works in another folder, and the record has
/// the path so. Called before there are other threads.
pub fn settle_named_file() {
    let choice = std::env::var(LOCAL_VAR).unwrap_or_default();
    if let Some(file) = named_file(&choice) {
        std::env::set_var(LOCAL_VAR, settled(file));
    }
}

/// `file` as the package manager writes it (`below` in packages/vpm/src/files/paths.velt).
fn settled(file: &Path) -> String {
    let file = crate::relpath::absolute(&crate::relpath::plain(file));
    let text = file.to_string_lossy();
    match cfg!(windows) {
        true => text.replace('\\', "/"),
        false => text.into_owned(),
    }
}

/// Which local files this command asks for.
fn local_choice(locked: bool) -> String {
    if locked {
        return "locked".into();
    }
    let choice = std::env::var(LOCAL_VAR).unwrap_or_default();
    match choice.is_empty() {
        true => "auto".into(),
        false => choice,
    }
}

/// Whether two registries, each a URL or a directory, are the same one.
fn same_place(a: &str, b: &str) -> bool {
    a == b || path(a) == path(b)
}

/// `$VELT_NATIVE_FROM_SOURCE`, which says whether fetched packages' libraries are built here
/// (`packages/vpm/src/install/native_libraries.velt` reads it and refuses what isn't a setting).
fn from_source_setting() -> String {
    std::env::var(FROM_SOURCE_VAR).unwrap_or_default()
}

/// The SHA-256 of the file at `path`, or "" without one.
fn hash_of(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let hash = Sha256::digest(&bytes);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

impl Tree {
    fn fetched(&self, loc: &Locations) -> Fetched {
        Fetched {
            kind: self.kind,
            dir: path(&self.dir),
            checksum: self.checksum.clone(),
            fetched_at: path(&self.fetched_at),
            cache: loc.cache.clone(),
        }
    }
}

impl Package {
    /// Adds the package to `graph`; `None` when its prebuilt library can't be read.
    fn add_to<'a>(
        &self,
        graph: &'a mut PackageGraph,
        manifest: &Manifest,
    ) -> Option<&'a mut GraphPackage> {
        let paths = |map: &BTreeMap<String, String>| {
            (map.iter())
                .map(|(name, dir)| (name.clone(), path(dir)))
                .collect::<BTreeMap<_, _>>()
        };
        let added = graph.add(&self.name, &path(&self.root), paths(&self.dependencies));
        configure(added, manifest);
        added.npm = paths(&self.npm);
        added.dev_dependencies.extend(self.dev_npm.iter().cloned());
        added.fetched = self.fetched;
        added.checkout = self.checkout;
        added.c_bundle = match (&self.prebuilt, &self.from_source) {
            (Some(dir), _) => {
                let lib = NativeLib::open(&path(dir), NativeOrigin::Prebuilt).ok()?;
                Some(CBundle::Prebuilt(Box::new(lib)))
            }
            (None, Some(dir)) => Some(CBundle::FromSource(path(dir))),
            (None, None) => None,
        };
        Some(added)
    }
}

/// The per-package compile settings of `manifest`: `paths`, `imports`, `hostModules`, `host`,
/// `jsx`, `define`, `nativeThreads` and `native.c`.
pub(crate) fn configure(package: &mut GraphPackage, manifest: &Manifest) {
    package.dev_dependencies = manifest.dev_dependencies.keys().cloned().collect();
    package.version = manifest.package.version.clone();
    package.entry = manifest.package.entry.clone();
    package.paths = manifest.paths.clone();
    package.imports = manifest.imports.clone();
    package.host_modules = manifest.host_modules.clone();
    package.host = manifest.host.clone();
    package.jsx_import_source = manifest.jsx.as_ref().and_then(|j| j.import_source.clone());
    package.define = manifest.define.clone();
    package.workers = manifest.workers.clone();
    package.native_threads = manifest.native_threads.clone();
    package.c_libraries = manifest.c_libraries.clone().unwrap_or_default();
    package.has_native_code = manifest.has_native_code();
}

#[cfg(test)]
mod tests;
