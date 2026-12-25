//! Parts of the value an `RwLock`'s `read` callback reads, stored outside the callback
//! (`super::stores`): JavaScript would share such a part, while Velt copies it, so a store of
//! one that is not an explicit copy is an error.

use rustc_hash::FxHashSet;

use super::regions::{holds_shared, Regions, IN, OUT};
use super::stores::{std_def, unshared};
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, TyKind};

/// Does storing `e` (reaching `bits`) into a place reaching `dest`, in an `RwLock`'s `read`
/// callback, put a part of the value it reads outside the callback? JavaScript would share that
/// part, while Velt copies it, so changes on either side would not show on the other: an error,
/// unless the value is an explicit copy (`structuredClone(…)`, `.clone()`) or a new object that
/// holds nothing that can be shared (`s.items.slice()` of a `number[]`).
pub(super) fn read_part(
    cx: &mut Ctx,
    r: &Regions,
    d: DefId,
    e: &Expr,
    (dest, bits): (u8, u8),
) -> bool {
    r.read.is_some()
        && dest & OUT != 0
        && bits & IN != 0
        && may_hold_lock_type(cx, r, e)
        && holds_part(cx, r, d, e)
}

/// Can `e` be, or hold, a part of the value a `read` callback reads? Only through a type the
/// value can hold (`Regions::lock_tys`), a class one of whose subclasses it holds, or a type
/// that may hide one (a type parameter, an interface, a function, `any`), in `e`'s type or the
/// type of what it widens (`Upcast`, `WrapSome`). Any type can when the value holds such a type
/// itself (`Regions::lock_opaque`). A fresh `{ status: number, body: string }` a function
/// returns cannot.
fn may_hold_lock_type(cx: &mut Ctx, r: &Regions, e: &Expr) -> bool {
    if r.lock_opaque {
        return true;
    }
    let mut x = e;
    loop {
        let mut seen = FxHashSet::default();
        if reaches_lock(cx, r, x.ty, &mut seen) {
            return true;
        }
        match &x.kind {
            E::Upcast(inner) | E::WrapSome(inner) => x = unshared(inner),
            _ => return false,
        }
    }
}

fn reaches_lock(
    cx: &mut Ctx,
    r: &Regions,
    t: crate::hir::TyId,
    seen: &mut FxHashSet<crate::hir::TyId>,
) -> bool {
    if cx.is_copy(t) || cx.is_string_value(t) || !seen.insert(t) {
        return false;
    }
    if seen.len() > 256 || r.lock_tys.contains(&t) {
        return true;
    }
    if let Some(ms) = cx.union_members(t) {
        return ms.into_iter().any(|m| reaches_lock(cx, r, m, seen));
    }
    match cx.ty.kind(t).clone() {
        TyKind::Array(e) | TyKind::Option(e, _) => reaches_lock(cx, r, e, seen),
        TyKind::Tuple(ts) => ts.into_iter().any(|x| reaches_lock(cx, r, x, seen)),
        TyKind::Adt(d, _) if crate::names_cause::holds_no_cause(cx, d) => false,
        TyKind::Adt(d, args) => {
            let Some(a) = cx.adt(d) else {
                return true;
            };
            let fields: Vec<crate::hir::TyId> = crate::names_errors::field_types(cx, &a.fields);
            let mut parts: Vec<crate::hir::TyId> =
                fields.into_iter().map(|f| cx.subst(f, &args)).collect();
            parts.extend(args.iter().copied());
            // A value of a class may be one of its subclasses.
            if cx.class_of(t).is_some() {
                let lock_classes: Vec<DefId> = r
                    .lock_tys
                    .iter()
                    .filter_map(|&l| match cx.ty.kind(l) {
                        TyKind::Adt(ld, _) => Some(*ld),
                        _ => None,
                    })
                    .collect();
                for s in super::regions::subclasses(cx, d) {
                    if lock_classes.contains(&s) {
                        return true;
                    }
                    if let Some(sa) = cx.adt(s) {
                        let own = &sa.fields[sa.own_fields_start..];
                        parts.extend(crate::names_errors::field_types(cx, own));
                    }
                }
            }
            parts.into_iter().any(|p| reaches_lock(cx, r, p, seen))
        }
        // Type parameters, interfaces, functions, `any`: they may hide anything.
        _ => true,
    }
}

/// May `e` (in body `d`) be, or hold, a part of the value the callback reads (`read_part`)?
fn holds_part(cx: &mut Ctx, r: &Regions, d: DefId, e: &Expr) -> bool {
    if !cx.is_shared_value(e.ty) || cx.is_string_value(e.ty) || r.mentions(cx, d, e) & IN == 0 {
        return false;
    }
    let mut x = unshared(e);
    while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
        x = unshared(inner);
    }
    match &x.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Clone),
            ..
        } => false,
        // Transferred by the check of a `read` nested in this one (what it does not report).
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Transfer),
            args,
        } if args.len() == 1 => holds_part(cx, r, d, &args[0]),
        E::Call {
            callee: Callee::Def(g, _),
            ..
        } if Some(*g) == cx.prelude_fn("structuredClone") => false,
        // A standard collection made from another (`new Map(s.m)`) holds its elements, which
        // can be parts only when its type arguments can.
        E::New { def, args, .. } if std_def(cx, *def) => {
            let elems = match cx.ty.kind(x.ty).clone() {
                TyKind::Adt(_, targs) => targs,
                _ => vec![],
            };
            let shared = elems
                .into_iter()
                .any(|t| cx.is_shared_value(t) && !cx.is_string_value(t));
            shared && args.iter().any(|y| holds_part(cx, r, d, y))
        }
        // A new array or object holds what it is made of.
        E::ArrayLit(xs) | E::Tuple(xs) | E::New { args: xs, .. } | E::AdtLit { fields: xs, .. } => {
            xs.iter().any(|y| holds_part(cx, r, d, y))
        }
        E::ConstArray(c) => c.elem_exprs(x.span.file).any(|y| holds_part(cx, r, d, &y)),
        _ => !(crate::fresh_returns::fresh_value(cx, x) && !holds_shared(cx, x.ty)),
    }
}
