//! What `velt dev` watches from its start, before a build has said what it reads.

use std::path::{Path, PathBuf};

use super::packages::manifest_files;
use super::watch::Watcher;

/// `watcher` before the first build of `input`: it covers the program's directories, manifest
/// and lockfile, so the first build is compared with what they held when it started. Files in
/// the package `cache` are written once (`velt add`, `velt install`: checksum-verified registry
/// packages) and compared from when the first build reports them, so a package fetched just
/// before `velt dev` started doesn't count as saved during the build.
pub(super) fn first_watcher(
    mut watcher: Watcher,
    input: Option<&Path>,
    cache: Option<&Path>,
) -> Watcher {
    watcher.seed(program_dirs(input));
    watcher.seed_files(manifest_files(input));
    if let Some(cache) = cache {
        watcher.written_once(cache);
    }
    watcher
}

/// The directories the program's own sources are in, watched from the first build on: the
/// entry file's directory, and in a package its root (with the manifest) and `src/`.
fn program_dirs(input: Option<&Path>) -> Vec<PathBuf> {
    let start = input
        .and_then(Path::parent)
        .filter(|d| !d.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let mut dirs = vec![start.clone()];
    if let Some(root) = vpm::manifest::find_package_root(&start) {
        dirs.push(root.join("src"));
        dirs.push(root);
    }
    dirs
}
