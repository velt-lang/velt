//! Closure arguments a call only keeps: when the call runs no code it is given
//! ([`runs_given_code`]: `hs.push(() => hs.length)` with `hs: (() => void)[]`, a function that
//! only stores its argument), it cannot run a closure argument before it returns, so the
//! closure's capture of what another argument lends the callee is no use during the call
//! ([`take_stored_captures`]). A closure argument that takes over what another argument only
//! borrows shares it ([`share_borrowed_captures`]), and closure arguments that are the only
//! users of an object they capture share it ([`share_object_captures`]).

use super::stores::{self, Stores};
use super::uses::{Access, Place, Use};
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
/// (the closure holds another reference to it, as in JavaScript), unless the closure modifies it;
/// of a class instance or an array it may change the inside (`this.subs.push(() => { this.n++; })`,
/// #5850), which happens after the call.
/// A call that may run code (a record's set may run a proxy's trap with the closure, a method of
/// an interface any code of its implementations) is left to `super::changed`, which shares an
/// object the closure only reads.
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

/// Where a use is among a call's: the argument, whether it is made while the argument is
/// evaluated, and its index there.
#[derive(Clone, Copy)]
pub(super) struct UseAt {
    arg: usize,
    nested: bool,
    index: usize,
}

impl UseAt {
    pub(super) fn of(self, uses: &mut ArgUses) -> &mut Use {
        let (direct, nested) = &mut uses[self.arg];
        match self.nested {
            true => &mut nested[self.index],
            false => &mut direct[self.index],
        }
    }
}

/// A closure argument that takes over a variable another argument of the call only borrows
/// (`derive(parts, () => parts.length)`) shares it instead, as JavaScript refers to one value
/// from both: the call's borrow stays valid, and the variable stays the caller's. Not when an
/// argument may modify the variable, or takes it over too. So does a closure made inside an
/// argument (`call(box, { inside: () => call(box, {}) })`, #5589): it holds a reference of its
/// own from when it is made, whether the argument keeps it, runs it or drops it, so the call's
/// borrow stays valid as well. Either way a closure that modifies the variable or takes the value
/// out of it keeps the conflict (`modifies_capture`, after the call is checked). Returns the
/// captures to share, with where their uses are.
pub(super) fn share_borrowed_captures(uses: &mut ArgUses) -> Vec<(UseAt, DefId, LocalId)> {
    let mut out = vec![];
    let sites = (uses.iter().enumerate())
        .flat_map(|(i, (direct, nested))| {
            let at = move |nested| {
                move |index| UseAt {
                    arg: i,
                    nested,
                    index,
                }
            };
            (0..direct.len())
                .map(at(false))
                .chain((0..nested.len()).map(at(true)))
        })
        .collect::<Vec<UseAt>>();
    for at in sites {
        let i = at.arg;
        let u = at.of(uses).clone();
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
            at.of(uses).access = Access::Shared;
            out.push((at, c, outer));
        }
    }
    out
}

/// Closure arguments that capture the same class instance or array (`by_reference`), when
/// those whole-variable captures are the call's only uses of it (#4967): `mount(() =>
/// view(count), () => title(count))`, where one closure changes the inside of `count` (a
/// signal's `get()` records the read). The callee may run the closures in any order and keep
/// them, as JS's would, and each sees the one object: their uses are shared, so the object is
/// counted (no `noalias`). A closure that reassigns or takes over the variable keeps the conflict
/// (`modifies_capture`, after the call is checked). Only closures passed as the arguments
/// themselves: a variable also used while an argument is evaluated (a closure given to the
/// receiver's own call, `p.then(() => log.push(1)).then(() => log.push(2))`) is left to the
/// other rules. The captures: (closure, variable).
pub(super) fn share_object_captures(
    uses: &mut ArgUses,
    by_reference: impl Fn(LocalId) -> bool,
) -> Vec<(DefId, LocalId)> {
    let whole = |u: &Use, root: LocalId| {
        u.capture.is_some_and(|(_, outer)| outer == root)
            && u.place.root == root
            && u.place.proj.is_empty()
    };
    let mut roots: Vec<LocalId> = vec![];
    for (direct, _) in uses.iter() {
        for u in direct {
            if let Some((_, outer)) = u.capture {
                if whole(u, outer) && by_reference(outer) && !roots.contains(&outer) {
                    roots.push(outer);
                }
            }
        }
    }
    let mut out = vec![];
    for root in roots {
        let place = Place { root, proj: vec![] };
        let mut args = 0;
        let mut only_captures = true;
        for (direct, nested) in uses.iter() {
            only_captures &= !nested.iter().any(|u| u.place.overlaps(&place));
            let mut here = false;
            for u in direct.iter().filter(|u| u.place.overlaps(&place)) {
                here = true;
                only_captures &= whole(u, root);
            }
            args += usize::from(here);
        }
        if !only_captures || args < 2 {
            continue;
        }
        for (direct, _) in uses.iter_mut() {
            for u in direct.iter_mut().filter(|u| u.place.overlaps(&place)) {
                u.access = Access::Shared;
                if let Some(cap) = u.capture {
                    if !out.contains(&cap) {
                        out.push(cap);
                    }
                }
            }
        }
    }
    out
}
