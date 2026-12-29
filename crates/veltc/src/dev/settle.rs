//! The program's packages before the first build of `velt dev`, and an interrupt that comes meanwhile.

use std::path::{Path, PathBuf};

use super::interrupt;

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
    let locked = build.locked;
    let settle = move || {
        let _ = crate::commands::project::Project::settle(&dir, locked, &target);
    };
    // A download may take long, and the supervisor may be told to end meanwhile.
    let Ok(settles) = std::thread::Builder::new().spawn(settle) else {
        return;
    };
    while !settles.is_finished() {
        if let Some(code) = interrupt::interrupted() {
            // What it leaves is whole: packages and the lockfile are renamed into place.
            velt_toolchain::cli::end_asked(super::tree::kill);
            std::process::exit(code);
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    if let Err(panic) = settles.join() {
        std::panic::resume_unwind(panic);
    }
}
