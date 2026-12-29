//! Whether the program may hold an overload set as an `any` (`crate::typeof_generic`): only then
//! does lowering keep the function a set was made from (velt_vir `set_identity.rs`), so until
//! live code may do it the walk leaves out the value a set's literal gives that field. Held as an
//! `any`, that function would reach std's code for functions held so, which a program that only
//! calls its sets doesn't need. A definition with such a literal is walked again, whole, once
//! live code may hold a set, as one with an `if (stdUsed(name) …)` block is.
//!
//! What may hold one is judged by type, and generously: a value put into an `any` or an
//! interface value, printed or thrown, and a type argument (std's generic code may put a value
//! of its type parameter into an `any`), whose type has a set in it.

use rustc_hash::FxHashSet;

use super::Walk;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, AdtKind, DefId, ExprKind as E, TyId, TyKind};

/// Does the walk leave out the functions sets are made from? Not in a `velt dev` build, whose
/// lowering starts from what the running version held.
pub(super) fn left_out(cx: &Ctx) -> bool {
    cx.overload_sets && !cx.lazy.live.sets_held && !cx.lazy.jit
}

/// The value a set's literal `e` gives the field of its function.
pub(super) fn set_fn<'e>(cx: &Ctx, e: &'e hir::Expr) -> Option<&'e hir::Expr> {
    match &e.kind {
        E::AdtLit { fields, .. } if cx.is_overload_set(e.ty) => fields.last(),
        _ => None,
    }
}

/// Notes what a definition (`program`: of the program's, not std's) puts into an `any` or an
/// interface value, prints or throws (`held`; `boxed`: what it doesn't throw, as what a type
/// parameter's value throws was thrown elsewhere), and the type arguments it gives (`targs`): live
/// code may hold a set as an `any` when one of `held` has a set in it, or a type argument has
/// and generic code puts a value of a type parameter into one.
pub(super) fn note_held(
    cx: &mut Ctx,
    (held, boxed): (&[TyId], &[TyId]),
    targs: &[TyId],
    program: bool,
) {
    if !left_out(cx) {
        return;
    }
    let boxes = cx.lazy.live.sets_generic.0 || boxed.iter().any(|&t| cx.ty.mentions_param(t));
    let given = cx.lazy.live.sets_generic.1 || {
        let mut seen = FxHashSet::default();
        targs.iter().any(|&t| holds_set(cx, t, &mut seen)) || program && base_holds_set(cx)
    };
    let mut seen = FxHashSet::default();
    let direct = held.iter().any(|&t| holds_set(cx, t, &mut seen));
    cx.lazy.live.sets_generic = (boxes, given);
    cx.lazy.live.sets_held = direct || boxes && given;
}

/// The type arguments that std's definition `d` gives, `w`'s from `from` on, without the one error type
/// for all: it stands where a protocol says what its steps throw (`Iterator<T, TReturn, Error>`), which
/// is no value of a type parameter. (The program's `Box<Error>` is.)
pub(super) fn leave_out_errors(cx: &Ctx, d: DefId, w: &mut Walk, from: usize) {
    let Some(error) = cx.ty.table.one_error else {
        return;
    };
    if !super::program_code(cx, d) {
        let given = w.targs.split_off(from);
        w.targs.extend(given.into_iter().filter(|&t| t != error));
    }
}

/// The types `w` puts into an `any`, or prints, `from` its first of each on. One it makes an
/// interface value of is in an `any` once that value is, whose type then says what it holds.
pub(super) fn boxed(cx: &Ctx, w: &Walk, from: (usize, usize)) -> Vec<TyId> {
    let into = (w.into_any[from.0..].iter())
        .filter(|x| cx.dynamic(x.1).is_some())
        .map(|x| x.0);
    into.chain(w.prints[from.1..].iter().map(|x| x.0)).collect()
}

/// Does `e` read the function of a set (a conversion between sets whose signature takes fewer
/// parameters, `body::expr::overload_set_casts`)?
pub(super) fn reads_fn(cx: &Ctx, e: &hir::Expr) -> bool {
    let E::Field { base, index, .. } = &e.kind else {
        return false;
    };
    let last = |d: &DefId| {
        cx.adt(*d)
            .is_some_and(|a| a.fields.len() == *index as usize + 1)
    };
    matches!(cx.ty.kind(base.ty), TyKind::Adt(d, _) if last(d)) && cx.is_overload_set(base.ty)
}

/// The definitions walked without a set's function: to walk again once a set may be held, or
/// where one's function is `read`.
pub(super) fn note_left(cx: &mut Ctx, left: Vec<DefId>, read: bool) {
    let live = &mut cx.lazy.live;
    live.sets_held |= read;
    live.sets_left.extend(left);
    if live.sets_held {
        live.todo.append(&mut live.sets_left);
    }
}

/// Does a class of the program's give its base a type argument with a set in it?
fn base_holds_set(cx: &Ctx) -> bool {
    let args = cx.info.iter().filter_map(|i| match i {
        DefInfo::Adt(a) if !cx.modules[a.module].is_std => match cx.ty.kind(a.base?) {
            TyKind::Adt(_, args) => Some(args),
            _ => None,
        },
        _ => None,
    });
    (args.flatten()).any(|&t| holds_set(cx, t, &mut FxHashSet::default()))
}

/// May a value of type `t` be, hold, take or give an overload set? A class of the program's (a
/// subclass may) and an interface of it may. A type parameter's values are judged where its
/// argument is given ([`note_held`]).
fn holds_set(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    let kind = cx.ty.kind(t).clone();
    let mut parts = crate::types::contents(&kind);
    match kind {
        TyKind::Dyn(d, _) if cx.dynamic(t).is_none() => {
            if cx.iface(d).is_some_and(|i| !cx.modules[i.module].is_std) {
                return true;
            }
        }
        TyKind::Closure(f) => {
            let info = cx.fn_info(f);
            parts.extend(info.params.iter().map(|p| p.ty));
            parts.push(info.ret);
        }
        TyKind::Adt(d, _) => {
            if cx.is_overload_set(t) {
                return true;
            }
            if let Some(a) = cx.adt(d).filter(|a| !cx.modules[a.module].is_std) {
                if a.kind == AdtKind::Class {
                    return true;
                }
                parts.extend(a.fields.iter().map(|f| f.ty));
                for m in a.methods.values() {
                    let info = cx.fn_info(m.def);
                    parts.extend(info.params.iter().map(|p| p.ty));
                    parts.push(info.ret);
                }
            }
            if let Some(e) = cx.enum_info(d) {
                parts.extend(e.variants.iter().flat_map(|v| v.payload.iter().copied()));
            }
        }
        _ => {}
    }
    parts.into_iter().any(|p| holds_set(cx, p, seen))
}
