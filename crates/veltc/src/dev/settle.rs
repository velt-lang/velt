//! The program's packages before the first build of `velt dev`.

use std::path::{Path, PathBuf};

/// Install the program's package (as its first build would) before the watcher looks at it, so
/// a lockfile the install writes (none yet, or a dependency added to the manifest) is there when
/// the watcher is seeded, not seen as saved during the first build, which would build again
/// right after it with no edit. What fails is left for the build to report.
pub(super) fn settle_lockfile(build: &crate::cli::BuildArgs) {
    let dir = build
        .input
        .as_deref()
        .and_then(Path::parent)
        .filter(|d| !d.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let target = build
        .target
        .clone()
        .unwrap_or_else(velt_codegen_cl::host_triple);
    let _ = crate::commands::project::Project::settle(&dir, build.locked, &target);
}
