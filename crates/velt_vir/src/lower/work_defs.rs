//! Which definitions the work of lowering (`Work`) is about (`program`).

use velt_sema::hir::{DefId, TyId};

use super::Work;

/// The function and type arguments `work` builds code for.
pub(super) fn work_target(work: &mut Work) -> Option<(&mut DefId, &mut Vec<TyId>)> {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => work_target(w),
        Work::Fn(d, a)
        | Work::Apart(d, a)
        | Work::Thunk(_, d, a)
        | Work::EnvDrop(d, a)
        | Work::EnvDropFrame(d, a)
        | Work::EnvClone(d, a)
        | Work::EnvTrace(d, a)
        | Work::EnvTransfer(d, a)
        | Work::EnvLeft(d, a, _)
        | Work::Tracked(d, a, _)
        | Work::Frozen(d, a, _, _, _)
        | Work::Poll(d, a)
        | Work::AsyncDrop(d, a)
        | Work::AsyncHand(d, a)
        | Work::AsyncCloseStart(d, a)
        | Work::GenThrow(d, a)
        | Work::GenReturn(d, a)
        | Work::GenError(d, a)
        | Work::ValuePoll(d, a)
        | Work::ValueDrop(d, a)
        | Work::GenNew(d, a)
        | Work::GenFree(d, a)
        | Work::GenTrace(d, a) => Some((d, a)),
        _ => None,
    }
}

/// The function `work` builds an instance (or a part) of.
pub(super) fn work_def(work: &Work) -> Option<DefId> {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => work_def(w),
        Work::Fn(d, _)
        | Work::Apart(d, _)
        | Work::Thunk(_, d, _)
        | Work::EnvDrop(d, _)
        | Work::EnvDropFrame(d, _)
        | Work::EnvClone(d, _)
        | Work::EnvTrace(d, _)
        | Work::EnvTransfer(d, _)
        | Work::EnvLeft(d, ..)
        | Work::Tracked(d, _, _)
        | Work::Frozen(d, _, _, _, _)
        | Work::Poll(d, _)
        | Work::AsyncDrop(d, _)
        | Work::AsyncHand(d, _)
        | Work::AsyncCloseStart(d, _)
        | Work::GenThrow(d, _)
        | Work::GenReturn(d, _)
        | Work::GenError(d, _)
        | Work::ValuePoll(d, _)
        | Work::ValueDrop(d, _)
        | Work::GenNew(d, _)
        | Work::GenFree(d, _)
        | Work::GenTrace(d, _) => Some(*d),
        _ => None,
    }
}
