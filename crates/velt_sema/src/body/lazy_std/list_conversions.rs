//! What tells a generic conversion of a dynamic value to a list (`v as T` in `load<T>`, called as
//! `load<Row[]>`, #8169): the array or tuple it makes reads its elements' members through `any`, so the
//! program's `any` tables need the member slots, as `v as Row[]` written out has them
//! (`body/expr/array_view_cast.rs` `note_array_view_target`). Which type `T` is only the program's
//! calls say.

use rustc_hash::FxHashSet;

use super::record_conversions::{given_to_own, gives};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// What one definition of a non-std module tells: the types in its code, the type arguments it gives
/// (`Walk::given`) and its `AnyTo` targets.
pub(super) fn note_generic_lists(
    cx: &mut Ctx,
    types: &[TyId],
    given: &[(Option<DefId>, TyId)],
    to: &[TyId],
) {
    if cx.any.is_none_or(|a| a.members) {
        return;
    }
    if !cx.lazy.generic_target {
        cx.lazy.generic_target = to.iter().any(|&t| may_be_list(cx, t));
    }
    if !cx.lazy.gives_list {
        let own = given_to_own(cx, given);
        cx.lazy.gives_list = gives(cx, types, &own, &mut |cx, t| holds_list(cx, t));
    }
    if cx.lazy.generic_target && cx.lazy.gives_list {
        cx.note_dyn_members(None);
    }
}

/// Is `t`, or a member of it, a type parameter or a type made of one (`T | null`, `T & Extra`)? (A
/// list of one, `T[]`, has the slots where it is written.)
fn may_be_list(cx: &mut Ctx, t: TyId) -> bool {
    let core = cx.present(t);
    let members = cx.union_members(core).unwrap_or_else(|| vec![core]);
    let param = |t: TyId| matches!(cx.ty.kind(cx.present(t)), TyKind::Param(_) | TyKind::Op(..));
    members.into_iter().any(param)
}

/// Does `t` hold an array or a tuple whose elements are read through `any`: not an array of numbers,
/// strings or booleans, whose elements are values?
fn holds_list(cx: &mut Ctx, t: TyId) -> bool {
    let (mut work, mut seen) = (vec![t], FxHashSet::default());
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t).clone();
        let list = match &kind {
            TyKind::Tuple(_) => true,
            TyKind::Array(e) => !matches!(
                cx.ty.kind(cx.present(*e)),
                TyKind::Str | TyKind::Bool | TyKind::Float(_) | TyKind::Int(_)
            ),
            _ => false,
        };
        if list {
            return true;
        }
        work.extend(crate::types::contents(&kind));
        work.extend(cx.union_members(t).unwrap_or_default());
    }
    false
}
