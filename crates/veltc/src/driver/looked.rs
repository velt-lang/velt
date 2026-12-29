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
