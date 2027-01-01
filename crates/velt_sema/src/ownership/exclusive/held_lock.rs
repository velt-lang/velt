//! The lock that a call of `with`, `read` or `write` holds stays the same until the call has ended:
//! `this.m.with((v) => { f(); … })`, where `f` puts another lock in `this.m`. The call borrows the handle
//! where it is, so such code would take it from under the callback. Then the call has a share of the
//! handle, as with one in a variable of its own (`const { m } = this; m.with(…)`).
//!
//! A share is a count that all workers with the lock write, which a short critical section shows. So only
//! where the callback may replace something on the way to the handle: itself or by what it calls
//! (`stores.rs`), or by code not known here (`runs_code.rs`), when a hook or function value of the program
//! replaces that field or an element of an array ([`Replaced`]).

use super::overlap::{Fields, Replaced};
use super::stores::Stores;
use super::uses::Collector;
use super::ArgUses;
use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as E, TyId, UseMode};
use crate::ownership::soft::make_share;

/// Share the handle `args[0]` (its uses at `uses[first]`) of a call that holds its lock while it runs
/// `args[1]`, where that may put another lock in its place (module docs).
pub(super) fn hold(
    col: &Collector<'_, '_>,
    args: &mut [Expr],
    uses: &mut ArgUses,
    first: usize,
    replaced: &Replaced,
) {
    let (cx, [lock, run]) = (col.cx, args) else {
        return;
    };
    match col.place_of(lock) {
        Some((p, UseMode::Borrow)) if !p.proj.is_empty() => {}
        _ => return,
    }
    if !on_the_way(lock, &|s| replaced.step(cx, s)) {
        return;
    }
    if let E::Closure(d) = run.kind {
        let own = || Fields::replaced_by(cx, col.stores, d);
        let hits = |f: Fields| on_the_way(lock, &|s| f.step(cx, s));
        if !Stores::runs_code_fn(cx, d) && !own().is_none_or(hits) {
            return;
        }
    }
    make_share(lock);
    let (mut direct, mut nested) = (vec![], vec![]);
    col.direct(lock, &mut direct, &mut nested);
    uses[first] = (direct, nested);
}

/// A step of the way to a place.
pub(super) enum Step {
    /// Field `.1` of a value of type `.0`.
    Field(TyId, u32),
    Elem,
}

/// Does `hit` take one of the steps to place `e`? A step that isn't seen is one.
fn on_the_way(e: &Expr, hit: &dyn Fn(Step) -> bool) -> bool {
    let mut x = e;
    loop {
        x = match &x.kind {
            E::Field { base, index, .. } if !hit(Step::Field(base.ty, *index)) => base,
            E::Index { base, .. } if !hit(Step::Elem) => base,
            E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => base,
            E::Local(..) | E::Global(_) => return false,
            _ => return true,
        };
    }
}

impl Fields {
    fn step(&self, cx: &Ctx, s: Step) -> bool {
        match s {
            Step::Field(base, index) => self.field(cx, base, index),
            Step::Elem => self.elems,
        }
    }
}
