//! A build by units whose lowering meets what its check left out: by units, the std functions
//! the check's walk didn't reach are std's unit's stubs, and where the walk misses one lowering
//! needs, lowering refuses (`velt_vir::refusing`). Such a program is checked and lowered again
//! whole-program, never an internal compiler error.

use super::{BuildError, BuildOptions, CheckScope, Session, VirFor};

/// `f`, a lowering: with `refusing`, one whose internal errors are its refusal.
pub(super) fn lower<T>(refusing: bool, f: impl FnOnce() -> T) -> Result<T, velt_vir::Refusal> {
    match refusing {
        true => velt_vir::refusing(f),
        false => Ok(f()),
    }
}

/// What a [`lower`] gave: a refusal sets `refused` to why where the caller asked for it (and
/// gives no program), else it is the internal error it was.
pub(super) fn refused<T>(
    lowered: Result<Result<T, BuildError>, velt_vir::Refusal>,
    refused: Option<&mut Option<String>>,
) -> Result<T, BuildError> {
    match (lowered, refused) {
        (Ok(lowered), _) => lowered,
        (Err(refusal), Some(slot)) => {
            *slot = Some(refusal.0);
            Err(BuildError::Ice("lowering refused".into()))
        }
        (Err(refusal), None) => Err(BuildError::Ice(refusal.0)),
    }
}

/// The program checked and lowered again with `whole`, the scope of a whole-program build, after
/// a lowering by units refused for `why`. `before`: the session's files and diagnostics from
/// before the check by units, which the check again starts from.
pub(super) fn whole_again(
    sess: &mut Session,
    opts: &BuildOptions,
    dest: VirFor,
    whole: &CheckScope,
    before: (usize, usize),
    why: &str,
) -> Result<velt_vir::vir::Program, BuildError> {
    eprintln!("velt-units: built whole-program: {why}");
    let mut sm = velt_common::SourceMap::new();
    for (_, f) in sess.sm.files().take(before.0) {
        sm.add(f.path.clone(), f.src.clone());
    }
    sess.sm = sm;
    sess.diagnostics.truncate(before.1);
    sess.stubbed = false;
    sess.pending_kept = None;
    let checked = super::check_program(sess, opts, whole)?;
    super::lower_checked(sess, opts, dest, checked, None)
}
