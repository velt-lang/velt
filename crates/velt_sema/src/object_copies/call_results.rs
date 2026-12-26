//! A call's result where a record of a wider value type is expected (#5945): `const w:
//! Record<string, string | number> = k.get()`. Where the functions called return a new record
//! each time (`crate::fresh_returns`), the copy the conversion makes is the only record the
//! program holds. Where one may return a record other code holds too (a field, a parameter, a
//! module constant), the copy is one like that of a variable's record: a view of the one record
//! from the next round on, where a write or an identity test may show it (`super::record_views`).
//!
//! Not where the program may write a value into the result that the record has no room for (`80`
//! into the `Record<string, string>` `defaults()` returned): a view stops there with a
//! `TypeError`, while the copy takes it. It stays a copy then.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::record_views::RecordViews;
use super::verdict::Facts;
use super::{record_widen, Copy};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, Expr, ExprKind as E, Nothing, TyId, TyKind};
use crate::visit_ref;

/// `copies` without those of a call's result that is new at every call.
pub(super) fn held(cx: &Ctx, mut copies: Vec<Copy>) -> Vec<Copy> {
    if copies.iter().all(|c| c.callees.is_empty()) {
        return copies;
    }
    let roots = copies.iter().flat_map(|c| c.callees.iter().copied());
    let fresh = crate::fresh_returns::fresh_functions(cx, roots);
    copies.retain(|c| c.callees.is_empty() || !c.callees.iter().all(|d| fresh.contains(d)));
    copies
}

/// The program could tell the copy `c` (number `ci`) of a call's result from the record: a view
/// in the next round, where nothing it may write to the view is a value the record can't hold.
pub(super) fn found(cx: &mut Ctx, (c, ci): (&Copy, usize), f: &Facts, views: &mut RecordViews) {
    if !views.takes(cx, c) {
        return;
    }
    // What a write through `any` stores isn't known.
    let through_any =
        record_widen::written(cx, (c, ci), (&[], f.writes), f.looks, &|_| true).is_some();
    if !through_any && writes_fit(cx, c, f.record_writes) {
        views.found.push(c.span);
    }
}

/// Is every value written to a record of the type of the copy `c` one the record copied holds?
/// A write in std's generic code is to a record of its own.
fn writes_fit(cx: &mut Ctx, c: &Copy, writes: &[(TyId, Span)]) -> bool {
    let std: FxHashSet<_> = (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect();
    let mut at: FxHashSet<Span> = FxHashSet::default();
    for &(t, span) in writes {
        if std.contains(&span.file) || record_widen::related_base(cx, t, c.from) {
            continue;
        }
        if cx.has_type_params(t) || record_widen::related_base(cx, t, c.to) {
            at.insert(span);
        }
    }
    let TyKind::Adt(_, args) = cx.ty.kind(c.from) else {
        return false;
    };
    let Some(&room) = args.get(1) else {
        return false;
    };
    crate::body::lazy_std::prepare_walk(cx);
    let values = values_written(cx, &at);
    at.iter().all(|s| match values.get(s) {
        Some(Written::Value(v)) => fits(cx, *v, room),
        Some(Written::Delete) => true,
        None => false,
    })
}

/// What a write to a record stores.
#[derive(Clone, Copy)]
enum Written {
    /// A value of this type.
    Value(TyId),
    /// `delete r[k]`.
    Delete,
}

/// What the writes at the spans `at` store, those of a form that says so (`r[k] = v`).
fn values_written(cx: &Ctx, at: &FxHashSet<Span>) -> FxHashMap<Span, Written> {
    let mut out = FxHashMap::default();
    if at.is_empty() {
        return out;
    }
    let mut look = |e: &Expr| {
        let E::Call {
            callee: Callee::Def(..),
            args,
        } = &e.kind
        else {
            return;
        };
        if !at.contains(&e.span) {
            return;
        }
        let w = match args.as_slice() {
            [_, _] => Written::Delete,
            [_, _, v] => Written::Value(stored(v).ty),
            _ => return,
        };
        out.insert(e.span, w);
    };
    // Of std's unit, the code the program has (`lazy_std::prepare_walk`).
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let Some(d) = &cx.defs[i] else { continue };
        match d {
            Def::Fn(f) => visit_ref::exprs(&f.body.block, &mut look),
            Def::Global(g) => visit_ref::exprs_in(&g.init, &mut look),
            _ => {}
        }
    }
    out
}

/// The value converted to the record's value type at a write.
fn stored(e: &Expr) -> &Expr {
    match &e.kind {
        E::WrapSome(x) | E::ToDyn { expr: x, .. } => stored(x),
        E::Variant { args, .. } if args.len() == 1 => stored(&args[0]),
        _ => e,
    }
}

/// Does a record of `room` values hold every value of type `t` as it is?
fn fits(cx: &mut Ctx, t: TyId, room: TyId) -> bool {
    if t == room {
        return true;
    }
    let (mut have, mut want) = (Parts::default(), Parts::default());
    have.add(cx, room);
    want.add(cx, t);
    (want.null <= have.null && want.undefined <= have.undefined)
        && (want.types.iter()).all(|&w| {
            let base = cx.widened(w);
            have.types
                .iter()
                .any(|&h| h == w || h == base || cx.one_type(h, w))
        })
}

/// The members of a type: a union's, an optional's payload, and which nothings it takes.
#[derive(Default)]
struct Parts {
    types: Vec<TyId>,
    null: bool,
    undefined: bool,
}

impl Parts {
    fn add(&mut self, cx: &mut Ctx, t: TyId) {
        if let Some(n) = cx.ty.nothing_of(t) {
            self.null |= n != Nothing::Undefined;
            self.undefined |= n != Nothing::Null;
        }
        if let Some(p) = cx.ty.opt_payload(t) {
            self.add(cx, p);
        } else if let Some(ms) = cx.union_members(t) {
            ms.into_iter().for_each(|m| self.add(cx, m));
        } else if !cx.ty.is_bottom(t) {
            self.types.push(t);
        }
    }
}
