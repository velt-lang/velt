//! How large a type is, written out.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{self, TyId, TyKind};

/// How large, written out, a type the search reaches may be ([`larger_than`]): a method of
/// `T<X>` that returns a `T<[X, X]>`, `T<[X, X, X]>` or `T<{ a: X; b: X }>` multiplies its type
/// at each step, and the walks over a type's parts (substitution's canonical object types, which
/// are named by their written form; `has_error`) take time in its written-out size (#4906). A
/// program past it counts as [`MAX_TYPES`] does.
pub(crate) const MAX_TYPE_SIZE: usize = 1 << 12;

/// Is `t`, written out, made of more than `most` types? Its parts are its type arguments,
/// elements and payloads, and an object type's fields (an object type made by substitution holds
/// its parts there, `{ a: X; b: X }` at a deeper `X`). Each type is measured once, so the count
/// costs a visit per distinct type, however often a part appears; a type that reaches itself
/// (a recursive object type) counts no more through itself.
pub(crate) fn larger_than(cx: &Ctx, t: TyId, most: usize) -> bool {
    type_size(cx, t, most) > most
}

/// How many types `t`, written out, is made of ([`larger_than`]); `most + 1` for one of more.
pub(crate) fn type_size(cx: &Ctx, t: TyId, most: usize) -> usize {
    fn size(cx: &Ctx, t: TyId, most: usize, memo: &mut FxHashMap<TyId, usize>) -> usize {
        if let Some(&s) = memo.get(&t) {
            return s;
        }
        memo.insert(t, 0);
        let k = cx.ty.kind(t);
        let mut parts = crate::types::children(k);
        if let TyKind::Adt(d, _) = k {
            if let Some(a) = cx.adt(*d).filter(|a| a.kind == hir::AdtKind::Anon) {
                parts.extend(a.fields.iter().map(|f| f.ty));
            }
        }
        let mut s = 1usize;
        for p in parts {
            s = s.saturating_add(size(cx, p, most, memo));
            if s > most {
                break;
            }
        }
        let s = s.min(most + 1);
        memo.insert(t, s);
        s
    }
    size(cx, t, most, &mut FxHashMap::default())
}
