//! What a build of a `velt dev` version looked at, for the version that is kept on disk (`dev/kept_start.rs`).

use std::time::SystemTime;

use velt_vir::vir;
use vpm::probe::{self, Seen};

use super::{compile_to_vir_linking, stamp, BuildError, BuildOptions, Session, VirFor};

/// What a build looked at, as a stamped build notes it.
pub struct Looked {
    pub(crate) seen: Seen,
    /// The manifests, lockfiles and workspace among it.
    pub(crate) project: Seen,
    pub(crate) began: SystemTime,
}

/// The build of `opts` for the JIT, noted in [`Session::looked`] where [`Session::looks`] asks for it.
pub(super) fn compile(sess: &mut Session, opts: &BuildOptions) -> Result<vir::Program, BuildError> {
    let Some(began) = sess.looks else {
        return compile_to_vir_linking(sess, opts, VirFor::Jit);
    };
    let mut project = Seen::default();
    let (program, seen) = probe::record(|| {
        let (_, noted) = probe::record(|| stamp::note_project(opts));
        probe::merge(noted.clone());
        project = noted;
        // Most of std's files are read by no build, and std's own checkout may be edited.
        if let Some(std) = velt_loader::std_root() {
            let print = super::all_std::std_print(&std);
            probe::note_tree(&std, print.as_deref().unwrap_or("unknown"));
        }
        compile_to_vir_linking(sess, opts, VirFor::Jit)
    });
    sess.looked = Some(Looked {
        seen,
        project,
        began,
    });
    program
}

/// Were the project files (manifests, lockfile, workspace) all settled before the run began: each
/// read's modification time older than `began` by the build cache's margin? One changed at or after
/// the start may have changed between resolve() reading it and here, with the graph then built from
/// what it was before, so what was made isn't kept; the next run, when it is settled, keeps it. (A file
/// replaced by one with an older time, `mv`, is the limit a modification-time stamp has.)
pub(crate) fn project_settled(project: &Seen, began: std::time::SystemTime) -> bool {
    /// FAT's 2 s, the coarsest time a file system keeps (`vpm::probe::is_settled`).
    const MARGIN: u128 = 2_000_000_000;
    let Ok(began) = began.duration_since(std::time::SystemTime::UNIX_EPOCH) else {
        return false;
    };
    let began = began.as_nanos();
    (project.read.values()).all(|r| r.stat.is_some_and(|(_, time)| time + MARGIN < began))
}
