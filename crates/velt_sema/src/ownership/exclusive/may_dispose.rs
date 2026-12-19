//! Whether dropping a value may run a `[Symbol.dispose]()`, which is code of the program: the
//! analyses that rely on nothing running in a stretch of code (`elems_stay`, `cursor_lets`) count
//! a drop that may be a value's last reference as running it.

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Can dropping a value of type `t` run a `[Symbol.dispose]()`?
pub(super) fn may_dispose(cx: &Ctx, t: TyId) -> bool {
    may_dispose_in(cx, t, false, &mut vec![])
}

/// [`may_dispose`] with `seen`: its class, a base or a subclass
/// of it declares one, or a part of it can (a field, element or payload)? An interface, function
/// or promise value may hold anything; a type parameter too, but inside a class's fields, where
/// the type arguments answer for it.
fn may_dispose_in(cx: &Ctx, t: TyId, in_adt: bool, seen: &mut Vec<TyId>) -> bool {
    if seen.contains(&t) {
        return false;
    }
    seen.push(t);
    match cx.ty.kind(t).clone() {
        TyKind::Param(_) => !in_adt,
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
            may_dispose_in(cx, x, in_adt, seen)
        }
        TyKind::Map(a, b) | TyKind::Result(a, b) => {
            may_dispose_in(cx, a, in_adt, seen) || may_dispose_in(cx, b, in_adt, seen)
        }
        TyKind::Tuple(xs) => xs.iter().any(|&x| may_dispose_in(cx, x, in_adt, seen)),
        TyKind::Adt(d, args) => {
            args.iter().any(|&x| may_dispose_in(cx, x, in_adt, seen))
                || adt_may_dispose(cx, d, seen)
        }
        TyKind::Dyn(..)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Promise(..)
        | TyKind::Op(..) => true,
        // Plain values and raw pointers hold nothing a drop releases.
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Literal(_)
        | TyKind::Symbol
        | TyKind::Simd(_)
        | TyKind::Ptr(_) => false,
        // A kind added later answers "may" until it is listed.
        #[allow(unreachable_patterns)]
        _ => true,
    }
}

/// [`may_dispose_in`] for the class (or other definition) `d` and its subclasses.
fn adt_may_dispose(cx: &Ctx, d: DefId, seen: &mut Vec<TyId>) -> bool {
    let Some(a) = cx.adt(d) else {
        return !matches!(cx.info[d.0 as usize], crate::defs::DefInfo::Enum(_));
    };
    let related: Vec<DefId> = (cx.adt_defs().iter())
        .copied()
        .filter(|&s| cx.class_extends(d, s) || cx.class_extends(s, d))
        .collect();
    if a.has_dispose
        || related
            .iter()
            .any(|&s| cx.adt(s).is_some_and(|b| b.has_dispose))
    {
        return true;
    }
    let fields: Vec<TyId> = (related.iter().chain(std::iter::once(&d)))
        .filter_map(|&s| cx.adt(s))
        .flat_map(|b| b.fields.iter().map(|f| f.ty))
        .collect();
    fields
        .into_iter()
        .any(|f| may_dispose_in(cx, f, true, seen))
}
