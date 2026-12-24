//! The generated body each canonical instance uses.

use rustc_hash::FxHashMap;

use velt_sema::hir::{DefId, TyId};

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
mod tests {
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
