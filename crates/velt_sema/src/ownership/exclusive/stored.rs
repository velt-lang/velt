//! Closure arguments a call only keeps: when the call runs no code it is given
//! ([`runs_given_code`]: `hs.push(() => hs.length)` with `hs: (() => void)[]`, a function that
//! only stores its argument), it cannot run a closure argument before it returns, so the
//! closure's capture of what another argument lends the callee is no use during the call
//! ([`take_stored_captures`]). A closure argument that takes over what another argument only
//! borrows shares it ([`share_borrowed_captures`]).

use super::stores::{self, Stores};
use super::uses::{Access, Use};
use super::ArgUses;
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, LocalId};

/// May the call run code it is given (a closure argument) before it returns? Not when every
/// function it may run is known and none runs code not known where it is called (`runs_code.rs`:
/// a call through a function value, of an interface's method or a method a subclass may
/// override, any operation on an `any` or `unknown`, an `await`), nor when it is an intrinsic
/// that runs no code of the program on its arguments.
pub(super) fn runs_given_code(cx: &Ctx, stores: &Stores, callee: &Callee, args: &[Expr]) -> bool {
    match callee {
        Callee::Intrinsic(i) => (args.iter()).any(|a| stores::runs_methods(cx, *i, a)),
        c => stores.runs_code(cx, c, args),
    }
}

/// Does a closure argument capture the whole of a variable another argument lends the callee
/// ([`take_stored_captures`])?
pub(super) fn has_lent_capture(uses: &ArgUses) -> bool {
    (uses.iter().enumerate()).any(|(i, (direct, _))| {
        direct
            .iter()
            .any(|u| lent_capture(u) && lent_elsewhere(uses, i, u))
    })
}

/// A closure's capture of a whole variable, which it takes over (`Owned`).
fn lent_capture(u: &Use) -> bool {
    u.capture.is_some() && u.access == Access::Move && u.place.proj.is_empty()
}

/// Is `u`'s place borrowed by an argument other than `i`, and moved by none?
fn lent_elsewhere(uses: &ArgUses, i: usize, u: &Use) -> bool {
    let mut others = (uses.iter().enumerate())
        .filter(|(j, _)| *j != i)
        .flat_map(|(_, (direct, nested))| direct.iter().chain(nested))
        .filter(|w| w.place.overlaps(&u.place))
        .peekable();
    others.peek().is_some() && others.all(|w| w.access != Access::Move)
}

/// The captures of closure arguments that a call which runs no code it is given
/// ([`runs_given_code`]) cannot use before it returns, taken out of `uses`. The closure is only
/// kept, so a whole variable another argument lends the callee may be captured too: as a share
/// (the closure holds another reference to it, as in JavaScript), unless the closure modifies it.
/// A call that may run code keeps the conflict: a record's set may run a proxy's trap with the
/// closure, a method of an interface any code of its implementations.
pub(super) fn take_stored_captures(uses: &mut ArgUses) -> Vec<(usize, Use)> {
    let mut out = vec![];
    for i in 0..uses.len() {
        let mut k = 0;
        while k < uses[i].0.len() {
            let u = &uses[i].0[k];
            if lent_capture(u) && lent_elsewhere(uses, i, u) {
                out.push((i, uses[i].0.remove(k)));
            } else {
                k += 1;
            }
        }
    }
    out
}

/// A closure argument that takes over a variable another argument of the call only borrows
/// (`derive(parts, () => parts.length)`) shares it instead, as JavaScript refers to one value
/// from both: the call's borrow stays valid, and the variable stays the caller's. Not when an
/// argument may modify the variable, or takes it over too. Returns the captures to share, with
/// where their uses are (argument, index).
pub(super) fn share_borrowed_captures(uses: &mut ArgUses) -> Vec<(usize, usize, DefId, LocalId)> {
    let mut out = vec![];
    for i in 0..uses.len() {
        for k in 0..uses[i].0.len() {
            let u = &uses[i].0[k];
            let Some((c, outer)) = u.capture else {
                continue;
            };
            if u.access != Access::Move || !u.place.proj.is_empty() || u.place.root != outer {
                continue;
            }
            let others = (uses.iter().enumerate())
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, (direct, nested))| direct.iter().chain(nested))
                .filter(|w| w.place.overlaps(&u.place));
            let mut borrowed = false;
            let mut only_borrows = true;
            for w in others {
                borrowed = true;
                only_borrows &= w.access == Access::Shared;
            }
            if borrowed && only_borrows {
                uses[i].0[k].access = Access::Shared;
                out.push((i, k, c, outer));
            }
        }
    }
    out
}
