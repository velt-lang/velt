//! A closure argument that captures an object another argument lends the callee to change
//! (sigx, #379: `topic.subscribe((d) => handler(d, topic.name))`, where `subscribe` adds to
//! `topic`'s subscribers; `props[k] = () => use(originalProps)` with `props` and `originalProps`
//! params that may be one record). Binding the object to a `const` first and capturing that
//! (`const t = topic; topic.subscribe((d) => handler(d, t.name))`) is accepted: the `const` is a
//! share, so the object is counted and loses `noalias`, and the callee's changes are what the
//! closure sees, as in JavaScript (semantics.md, "`noalias`, `readonly` and exclusivity"). The
//! capture is made that share itself ([`share_changed_captures`]).
//!
//! Only for a conflict the call would report otherwise, only a closure's capture of a whole
//! variable holding a class instance, an array or an interface value, only for a closure that
//! leaves its own params as they are ([`keeps_params`]), and only when no argument moves the
//! object or changes it while being evaluated. A closure that assigns the variable or
//! takes the object over keeps the conflict (`modifies_capture`, after the call is checked).

use super::uses::{Access, Use};
use super::ArgUses;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, LocalId};

/// Does closure `c` leave its declared params as they are (no assignment, no change inside)?
/// A closure that changes one may be changing the object it reads through a capture
/// (`grid.forEach((row) => row.push(grid.length))`, `apply(ys, (v) => v.push(ys.length))`):
/// that keeps the conflict.
pub(super) fn keeps_params(cx: &Ctx, c: DefId) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return false;
    };
    let first = f.captures.len() + usize::from(f.self_ty.is_some());
    (f.params.get(first..).unwrap_or(&[]).iter())
        .all(|p| !f.body.locals[p.local.0 as usize].mutable)
}

/// The captures of whole variables holding an object (`by_reference`) that another argument
/// passes the callee mutably borrowed or borrowed, taken out of `uses` to be shared: the
/// closure holds another reference to the object, as a `const` bound to it first would. `None`
/// when a use of such a variable rules it out (a move, a change while an argument is evaluated),
/// or when there is none.
pub(super) fn share_changed_captures(
    uses: &mut ArgUses,
    by_reference: impl Fn(LocalId) -> bool,
    keeps_params: impl Fn(DefId) -> bool,
) -> Option<Vec<(DefId, LocalId)>> {
    let capture = |u: &Use| -> Option<(DefId, LocalId)> {
        let (c, outer) = u.capture?;
        let whole = u.place.proj.is_empty() && u.access != Access::Unique;
        (whole && by_reference(outer) && keeps_params(c)).then_some((c, outer))
    };
    let mut taken = vec![];
    for i in 0..uses.len() {
        let mut k = 0;
        while k < uses[i].0.len() {
            let u = &uses[i].0[k];
            let Some(cap) = capture(u) else {
                k += 1;
                continue;
            };
            let place = u.place.clone();
            let mut lent = false;
            for (j, (direct, nested)) in uses.iter().enumerate() {
                if nested.iter().any(|w| w.place.overlaps(&place)) {
                    return None;
                }
                for w in direct.iter().filter(|w| w.place.overlaps(&place)) {
                    if j == i {
                        continue;
                    }
                    match w.access {
                        Access::Move if w.capture.is_none() => return None,
                        Access::Unique => lent = true,
                        _ => {}
                    }
                }
            }
            if lent {
                uses[i].0.remove(k);
                if !taken.contains(&cap) {
                    taken.push(cap);
                }
            } else {
                k += 1;
            }
        }
    }
    (!taken.is_empty()).then_some(taken)
}
