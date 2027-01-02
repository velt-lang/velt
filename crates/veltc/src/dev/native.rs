//! C libraries in the `velt dev` JIT host (docs/internals/design/c-ffi.md "Where libraries come
//! from"): the system libraries and those packages build from `sources`, loaded into the host
//! (nothing is linked); a change to a package's C sources restarts the host instead of swapping
//! ([`Fingerprint`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vpm::PackageGraph;

use super::handover::ReadFile;
use super::watch::{contents_hash, SLACK};

/// Open the C libraries a version of the program calls (`c_libs`, a session's): system libraries,
/// and those packages build from `sources`, built first if a source changed.
pub fn load_c_libraries(
    opts: &crate::driver::BuildOptions,
    c_libs: &[String],
) -> Result<(), String> {
    load_c_libraries_if(opts, c_libs, || Ok(()))
}

/// [`load_c_libraries`], where `holds` says so once they are built and before any of them is loaded.
pub fn load_c_libraries_if(
    opts: &crate::driver::BuildOptions,
    c_libs: &[String],
    holds: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let (system, files) = crate::native::c_dev_libraries(opts.packages.as_ref(), c_libs)?;
    holds()?;
    velt_codegen_cl::load_c_libraries(&system)?;
    velt_codegen_cl::load_c_library_files(&files)
}

/// When the C sources of the libraries built here were last changed: a different fingerprint
/// after a rebuild means the running host has stale native code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fingerprint(Vec<(PathBuf, Option<SystemTime>)>);

impl Fingerprint {
    /// The fingerprint of `graph`'s C libraries built from source.
    pub fn of(graph: Option<&PackageGraph>) -> Fingerprint {
        Fingerprint(
            source_files(graph)
                .into_iter()
                .map(|f| {
                    let t = std::fs::metadata(&f).and_then(|m| m.modified()).ok();
                    (f, t)
                })
                .collect(),
        )
    }
}

/// What the C sources, and the packages' manifests, held before a build, by hash, of those saved so shortly before it that the watcher can't
/// tell them from ones saved during it (`watch`'s `SLACK`): else it would build again for a file that is new.
pub struct Early(HashMap<PathBuf, u64>);

impl Early {
    pub fn of(graph: Option<&PackageGraph>) -> Early {
        let recent = |f: &PathBuf| {
            let saved = std::fs::metadata(f).and_then(|m| m.modified()).ok();
            // (With the time from the supervisor's start to this one's.)
            saved.is_some_and(|t| t.elapsed().map_or(true, |ago| ago < 5 * SLACK))
        };
        let read = |path: PathBuf| {
            let hash = contents_hash(&std::fs::read(&path).ok()?);
            Some((path, hash))
        };
        let all = watched_files(graph).into_iter();
        Early(all.filter(recent).filter_map(read).collect())
    }

    /// The C sources and manifests there are after the build ([`watched_files`]).
    pub fn read_files(&self, graph: Option<&PackageGraph>) -> Vec<ReadFile> {
        let known = |path: PathBuf| ReadFile {
            contents: self.0.get(&path).copied(),
            path,
        };
        watched_files(graph).into_iter().map(known).collect()
    }
}

/// The files of `graph`'s packages that `velt dev` watches besides the Velt sources: the C sources
/// and the manifests that can be edited here.
pub fn watched_files(graph: Option<&PackageGraph>) -> Vec<PathBuf> {
    let mut all = source_files(graph);
    all.extend(super::packages::edited_manifests(graph));
    all
}

/// The C sources of the libraries packages build here.
pub fn source_files(graph: Option<&PackageGraph>) -> Vec<PathBuf> {
    let mut out = vec![];
    // A package's C sources: all of `native/` is what they are built from.
    for pkg in graph.into_iter().flat_map(|g| g.packages()) {
        if matches!(pkg.c_bundle, Some(vpm::graph::CBundle::FromSource(_))) {
            collect(&pkg.root.join(vpm::manifest::C_SOURCES_DIR), &mut out);
        }
    }
    out.sort();
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name();
        if path.is_dir() {
            if name != "target" && name != ".git" {
                collect(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}
