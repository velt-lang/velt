//! The lock that a call of `with`, `read` or `write` holds stays the same until the call has ended:
//! `this.m.with((v) => { f(); … })`, where `f` puts another lock in `this.m`. The call borrows the handle
//! where it is, so such code would take it from under the callback. Then the call has a share of the
//! handle, as with one in a variable of its own (`const { m } = this; m.with(…)`).
//!
//! A lock that is itself a variable, or a value made for the call, needs none. For any other, one read from
//! a field or an element, the share is left out only where it is known that nothing on the way to it is
//! replaced meanwhile: the callback is written in the call, runs no code that isn't known here
//! (`runs_code.rs`), and what it replaces is known (`stores.rs`) and is none of that. (A share is a count
//! that all workers with the lock write, which a short critical section shows.)

use super::overlap::Fields;
use super::stores::Stores;
use super::uses::Collector;
use super::ArgUses;
use crate::hir::{Expr, ExprKind as E};
use crate::ownership::soft::make_share;

/// Share the handle `args[0]` (its uses at `uses[first]`) of a call that holds its lock while it runs
/// `args[1]`, where that may put another lock in its place (module docs).
pub(super) fn hold(col: &Collector<'_, '_>, args: &mut [Expr], uses: &mut ArgUses, first: usize) {
    let (cx, [lock, run]) = (col.cx, args) else {
        return;
    };
    let known = match run.kind {
        E::Closure(d) if !Stores::runs_code_fn(cx, d) => Fields::replaced_by(cx, col.stores, d),
        _ => None,
    };
    let replaces = |step: &E| match (&known, step) {
        (Some(f), E::Field { base, index, .. }) => f.field(cx, base.ty, *index),
        (Some(f), E::Index { .. }) => f.elems,
        _ => true,
    };
    if !on_the_way(lock, &replaces) {
        return;
    }
    make_share(lock);
    let (mut direct, mut nested) = (vec![], vec![]);
    col.direct(lock, &mut direct, &mut nested);
    uses[first] = (direct, nested);
}

/// Does `replaces` hold for a step of the way to `lock`? One read out of a value that isn't seen (a
/// call's) may be anywhere.
fn on_the_way(lock: &Expr, replaces: &dyn Fn(&E) -> bool) -> bool {
    let (mut x, mut steps) = (lock, 0);
    loop {
        x = match &x.kind {
            E::Field { .. } | E::Index { .. } if replaces(&x.kind) => return true,
            E::Field { base, .. } | E::Index { base, .. } => {
                steps += 1;
                base
            }
            E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => base,
            E::Local(..) | E::Global(_) => return false,
            _ => return steps > 0,
        };
    }
}
