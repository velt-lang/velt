//! Which definitions the work of lowering (`Work`) is about (`program`).

use rustc_hash::FxHashMap;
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
        | Work::Thunk(_, d, a)
        | Work::EnvDrop(d, a)
        | Work::EnvDropFrame(d, a)
        | Work::EnvClone(d, a)
        | Work::EnvTrace(d, a)
        | Work::EnvTransfer(d, a)
        | Work::Tracked(d, a, _)
        | Work::Frozen(d, a, _, _, _)
        | Work::Poll(d, a)
        | Work::AsyncDrop(d, a)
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
        | Work::Thunk(_, d, _)
        | Work::EnvDrop(d, _)
        | Work::EnvDropFrame(d, _)
        | Work::EnvClone(d, _)
        | Work::EnvTrace(d, _)
        | Work::EnvTransfer(d, _)
        | Work::Tracked(d, _, _)
        | Work::Frozen(d, _, _, _, _)
        | Work::Poll(d, _)
        | Work::AsyncDrop(d, _)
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

/// The generated definitions by canonical instance (`hir::Program::generated` with canonical
/// type arguments). Two instances can have one canonical form, such as two unions that erase to
/// one layout, and their generated bodies are then the same code; which one is used must not
/// depend on the map's iteration order (#2243: it changed from run to run), so the smallest
/// `DefId` wins.
pub(super) fn canonical_generated(
    entries: impl IntoIterator<Item = ((DefId, Vec<TyId>), DefId)>,
) -> FxHashMap<(DefId, Vec<TyId>), DefId> {
    let mut map: FxHashMap<(DefId, Vec<TyId>), DefId> = FxHashMap::default();
    for (key, body) in entries {
        let kept = map.entry(key).or_insert(body);
        *kept = (*kept).min(body);
    }
    map
}

#[cfg(test)]
mod canonical_generated_tests {
    use super::*;

    /// Two instances with one canonical form: whatever order they come in, the same body.
    #[test]
    fn the_same_body_whatever_the_order() {
        let key = (DefId(7), vec![TyId(3)]);
        let a = ((key.clone(), DefId(20)), (key.clone(), DefId(12)));
        let other = ((DefId(7), vec![TyId(4)]), DefId(30));
        let forward = canonical_generated([a.0.clone(), a.1.clone(), other.clone()]);
        let backward = canonical_generated([other, a.1, a.0]);
        assert_eq!(forward, backward);
        assert_eq!(forward[&key], DefId(12));
    }
}
