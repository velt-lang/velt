//! Whether the packages of the running program are still those that its manifests name: a path of
//! another folder, a dependency more or less. No reload takes such a change in, as what a host builds
//! with is settled at its start, so the program is restarted.

use std::path::{Path, PathBuf};

use vpm::manifest::{LOCAL_FILE, MANIFEST_FILE};

use crate::commands::project::Project;
use crate::driver::BuildOptions;

/// The files that say which packages a program has.
const SAY: [&str; 4] = [
    MANIFEST_FILE,
    LOCAL_FILE,
    vpm::lockfile::LOCK_FILE,
    vpm::workspace::WORKSPACE_FILE,
];

/// Whether the packages `opts` was made with are others now. `changed` are the files that were saved, none
/// when nobody knows which. A manifest that is wrong is a change: the build of the next version says why.
pub(super) fn are_others(opts: &BuildOptions, locked: bool, changed: &[PathBuf]) -> bool {
    let says = |file: &PathBuf| {
        SAY.iter()
            .any(|name| file.file_name() == Some(name.as_ref()))
    };
    let Some(graph) = &opts.packages else {
        return false;
    };
    let Some(root) = graph.packages().first().map(|p| p.root.as_path()) else {
        return false;
    };
    if !changed.is_empty() && !changed.iter().any(says) {
        return false;
    }
    now(root, locked, &opts.target()).as_ref() != Some(graph)
}

fn now(root: &Path, locked: bool, target: &str) -> Option<vpm::PackageGraph> {
    let project = Project::settled(root, locked, target).ok()??;
    Some(project.graph)
}

/// The manifests of the packages of `graph` that can be edited here, the program's own among them: a
/// dependency by its path, another workspace member. What one says counts for the program as its own does (its
/// `define`, its dependencies), and a fetched one is written once.
pub(crate) fn edited_manifests(graph: Option<&vpm::PackageGraph>) -> Vec<PathBuf> {
    (graph.into_iter().flat_map(|g| g.packages()))
        .filter(|p| !p.fetched)
        .map(|p| p.root.join(MANIFEST_FILE))
        .filter(|f| f.is_file())
        .collect()
}

/// The package manifest and lockfile, when the program is in a package.
pub(super) fn manifest_files(input: Option<&Path>) -> Vec<PathBuf> {
    let start = input
        .and_then(Path::parent)
        .filter(|d| !d.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    match vpm::manifest::find_package_root(&start) {
        Some(root) => vec![
            root.join(vpm::manifest::MANIFEST_FILE),
            root.join(vpm::lockfile::LOCK_FILE),
        ],
        None => vec![],
    }
}
