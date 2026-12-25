//! [`ANY_COLLECTIONS`]: can the program hold a std `Set`, a prelude `Map` whose keys are not
//! strings, or a class extending either, as `any`? It can only where one of those types is live,
//! and that is when the name is noted for `stdUsed`, as [`super::ANY_BIGINT`] is for velt/math's
//! `BigInt`. Lowering notes it too, where it builds the `any` reflection of such a type, so std
//! code guarded by `if (stdUsed("anyCollections") …)` (comparing their members through `any`) is
//! compiled only in a program that has one: a program comparing other values held as `any` builds
//! none of it.

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The `stdUsed` name of "the program can hold a `Set`, a `Map` with keys that are not strings, or
/// a subclass of either, as `any`" (module docs).
pub const ANY_COLLECTIONS: &str = "anyCollections";

/// Notes [`ANY_COLLECTIONS`] once a live type is such a collection.
pub(super) fn collections_root(cx: &mut Ctx) {
    if cx.lazy.live.std_noted.contains(ANY_COLLECTIONS) {
        return;
    }
    let (map, set) = (cx.prelude_adt("Map"), cx.prelude_adt("Set"));
    if map.is_none() && set.is_none() {
        return;
    }
    // A value of a type parameter put into an `any` can be one ([`Ctx::lazy`]'s `dyn_generic`).
    let found = cx.lazy.dyn_generic
        || (cx.lazy.live.types.iter()).any(|&t| keyed_collection(cx, t, (map, set)));
    if found {
        super::note_std_uses(cx, vec![ANY_COLLECTIONS.to_string()], vec![]);
    }
}

/// Is `t` a `Set` (the class `set`), a `Map` (`map`) with keys that aren't strings and no type
/// parameter in it, or a class extending either (a subclass of a `Map` with any keys)?
fn keyed_collection(cx: &Ctx, t: TyId, (map, set): (Option<DefId>, Option<DefId>)) -> bool {
    let TyKind::Adt(d, args) = cx.ty.kind(t) else {
        return false;
    };
    if Some(*d) == set {
        return true;
    }
    if Some(*d) == map {
        // `Map<K, V>` itself (its methods' `this`), and one of a field of a generic class as it is
        // declared (a `Record`'s `Map<symbol, V>`), holds nothing: its instances are types of
        // their own.
        let key = args.first().map(|k| cx.ty.kind(*k));
        let open = args.iter().any(|&a| cx.ty.mentions_param(a));
        return !open && !matches!(key, Some(TyKind::Str));
    }
    let mut base = cx.adt(*d).and_then(|a| a.base);
    while let Some(b) = base {
        let TyKind::Adt(e, _) = cx.ty.kind(b) else {
            return false;
        };
        if Some(*e) == set || Some(*e) == map {
            return true;
        }
        base = cx.adt(*e).and_then(|a| a.base);
    }
    false
}
