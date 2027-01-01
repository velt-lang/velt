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
//! variable holding a class instance, an array or an interface value, and only when no argument
//! moves the object or changes it while being evaluated. A closure that assigns the variable or
//! takes the object over keeps the conflict (`modifies_capture`, after the call is checked). A
//! closure that changes its own param may change the object through it too (`grid.forEach((row)
//! => row.push(grid.length))`): that is what the `const` form does as well. So may one that calls a
//! changing method of a captured interface value (`ctx.onMounted(() => ctx.onUnmounted(f))`, #6517).
//! For an array that holds only where the callee just keeps the closure, as the callee may be walking
//! it. A class instance a closure argument changes is shared too, whatever the callee does with either
//! (`box.run(() => box.bump())`, [`share_changing_captures`]).

use super::uses::{Access, Use};
use super::ArgUses;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, LocalId, TyId, TyKind};

/// The captures of whole variables holding an object (`by_reference`) that another argument
/// passes the callee mutably borrowed or borrowed, taken out of `uses` to be shared: the
/// closure holds another reference to the object, as a `const` bound to it first would. `None`
/// when a use of such a variable rules it out (a move, a change while an argument is evaluated),
/// or when there is none. `kept`: the callee only keeps the closures it is given, so one made
/// inside an argument (the rest array of `hs.unshift(() => { this.n++; })`) is as one passed itself.
///
/// So are those of a data object (`data`) of which the callee changes what a part refers to, an array or
/// an instance (`props.items.map((t) => props.row(t))`): the object holds the same parts before and after.
pub(super) fn share_changed_captures(
    uses: &mut ArgUses,
    kept: bool,
    by_reference: impl Fn(LocalId) -> bool,
    data: impl Fn(LocalId) -> bool,
) -> Option<Vec<(DefId, LocalId)>> {
    let capture = |u: &Use| -> Option<(DefId, LocalId)> {
        let (c, outer) = u.capture?;
        let whole = u.place.proj.is_empty() && u.access != Access::Unique;
        (whole && (by_reference(outer) || data(outer))).then_some((c, outer))
    };
    if kept {
        for (direct, nested) in uses.iter_mut() {
            let (made, other) =
                (std::mem::take(nested).into_iter()).partition(|u| capture(u).is_some());
            *nested = other;
            direct.extend::<Vec<Use>>(made);
        }
    }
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
                        Access::Unique if data(cap.1) && !in_part(w) => return None,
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

/// Is `t` the type of a data object: one of fields, which is no class instance?
pub(super) fn data_object(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.adt(*d).is_some_and(|a| a.kind != AdtKind::Class))
}

/// Does `w` change only what a part of the variable refers to?
fn in_part(w: &Use) -> bool {
    w.identity && w.capture.is_none() && !w.place.proj.is_empty()
}

/// The captures of whole variables holding a class instance (`instance`) by closures that are
/// arguments themselves and change it, or that change it beside a callee that does, taken out of
/// `uses` to be shared. The other arguments only borrow the variable: a move, or any use while an
/// argument is evaluated, rules it out (`None`), as does having none.
pub(super) fn share_changing_captures(
    uses: &mut ArgUses,
    instance: impl Fn(LocalId) -> bool,
) -> Option<Vec<(DefId, LocalId)>> {
    let capture =
        |u: &Use| (u.capture).filter(|&(_, outer)| u.place.proj.is_empty() && instance(outer));
    let mut taken = vec![];
    for i in 0..uses.len() {
        for u in uses[i].0.clone() {
            let Some(cap) = capture(&u) else {
                continue;
            };
            let mut others = (uses.iter().enumerate())
                .flat_map(|(j, (direct, nested))| {
                    (direct.iter().map(move |w| (j, false, w)))
                        .chain(nested.iter().map(move |w| (j, true, w)))
                })
                .filter(|(j, nested, w)| {
                    (*j != i || *nested) && w.capture.is_none() && w.place.overlaps(&u.place)
                })
                .peekable();
            if others.peek().is_none() {
                continue;
            }
            if others.any(|(_, nested, w)| nested || w.access == Access::Move) {
                return None;
            }
            if !taken.contains(&cap) {
                taken.push(cap);
            }
        }
    }
    for (direct, _) in uses.iter_mut() {
        direct.retain(|u| !u.capture.is_some_and(|c| taken.contains(&c)));
    }
    (!taken.is_empty()).then_some(taken)
}
