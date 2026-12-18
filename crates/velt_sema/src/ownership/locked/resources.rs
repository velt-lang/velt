//! A resource without `clone()` that a `with` callback stores into the locked value as itself
//! (`stores.rs` `transferable`: it cannot be copied), from a variable of the function making the
//! callback (#2613). The value is then reachable from every thread that takes the lock, so the
//! store must be the last reference to it, as a channel send checks:
//! - a variable the function owns (a local, an owned parameter), not used after the callback, is
//!   taken along into the lock (captured by move, `moves.rs`): the callback's environment is
//!   transferred before the lock is taken, which checks it is the only reference (count 1; a
//!   caller that kept a copy of an owned parameter stops the program there, as a send would), and
//!   it is dropped under the lock, so no reference is released outside it;
//! - a parameter the function only borrows is still its caller's, which keeps using it: an error;
//! - any other variable that cannot move (a binding that borrows a part of something else, one
//!   captured by another closure or in a cell, one declared outside a loop around the `with`)
//!   would keep its reference outside the lock: an error too.
//!
//! An `RwLock`'s `write` callback takes such a resource along the same way (velt_vir
//! async_fn/sync.rs `mutex_with`), and nothing else (`super::moves` is a `Mutex`'s only); a `read`
//! callback cannot store into the value.

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use super::later::later_use;
use super::moves::movable;
use super::values::Resolver;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, LocalId, PassMode};

/// The variables of `inward` (stored as themselves) callback `c` takes along or that are errors;
/// `take`: `c` is written at a `Mutex`'s `with` or an `RwLock`'s `write`, so it may take
/// variables along. Returns the
/// variables handled here, which `later_uses` then leaves alone when they were errors.
pub(super) fn into_lock(
    cx: &mut Ctx,
    res: &mut Resolver,
    c: DefId,
    take: bool,
    inward: &[(LocalId, Span, bool)],
    reported: &mut FxHashSet<Span>,
) -> FxHashSet<LocalId> {
    let mut refused = FxHashSet::default();
    let Some(f) = res.parent(cx, c) else {
        return refused;
    };
    let at = cx.fn_info(c).span;
    let mut moved = FxHashSet::default();
    for &(l, stored, itself) in inward {
        if !itself || !moved.insert(l) {
            continue;
        }
        let Some(Def::Fn(body)) = &cx.defs[f.0 as usize] else {
            continue;
        };
        let borrowed = body.params[body.captures.len()..]
            .iter()
            .any(|p| p.local == l && matches!(p.mode, PassMode::Borrow | PassMode::BorrowMut));
        if borrowed {
            refused.insert(l);
            if reported.insert(stored) {
                borrowed_error(cx, f, l, stored);
            }
            continue;
        }
        if !take || later_use(cx, f, l, at).is_some() {
            // A callback passed on rather than written at the call, or a later use, which
            // `later_uses` reports.
            continue;
        }
        if !movable(cx, f, c, l, at) {
            refused.insert(l);
            if reported.insert(stored) {
                stays_error(cx, f, l, stored);
            }
            continue;
        }
        if let Some(Def::Fn(cb)) = &mut cx.defs[c.0 as usize] {
            if let Some(cap) = cb.captures.iter_mut().find(|cap| cap.outer == l) {
                cap.mode = PassMode::Owned;
                cap.share = false;
            }
        }
    }
    refused
}

/// The parameter `l` of `f`, which `f` borrows, is stored into the locked value as itself at
/// `stored`.
fn borrowed_error(cx: &mut Ctx, f: DefId, l: LocalId, stored: Span) {
    let (name, ty) = match &cx.defs[f.0 as usize] {
        Some(Def::Fn(body)) => {
            let local = &body.body.locals[l.0 as usize];
            (local.name.clone(), local.ty)
        }
        _ => return,
    };
    let part = cx.uncopyable_part(ty).unwrap_or(ty);
    let pn = cx.display(part);
    cx.error(
        Diagnostic::error(
            format!("this stores `{name}` in the locked value, but `{name}` is a parameter its caller still holds"),
            stored,
        )
        .with_note(format!("`{pn}` owns a resource and has no `clone()`, so the locked value would share it with the caller, and other threads would change its count while the caller holds it"))
        .with_note(format!("pass `{name}` on as the last reference (store it in the caller, which owns it, or send it over a channel), or give `{pn}` a `clone()` method and store `{name}.clone()`")),
    );
}

/// Variable `l` of `f`, which cannot be taken along into the lock, is stored into the locked
/// value as itself at `stored`.
fn stays_error(cx: &mut Ctx, f: DefId, l: LocalId, stored: Span) {
    let (name, ty) = match &cx.defs[f.0 as usize] {
        Some(Def::Fn(body)) => {
            let local = &body.body.locals[l.0 as usize];
            (local.name.clone(), local.ty)
        }
        _ => return,
    };
    let part = cx.uncopyable_part(ty).unwrap_or(ty);
    let pn = cx.display(part);
    cx.error(
        Diagnostic::error(
            format!("this stores `{name}` in the locked value, but `{name}` also stays where it is"),
            stored,
        )
        .with_note(format!("`{pn}` owns a resource and has no `clone()`, so it can only go into the lock as the last reference, and `{name}` cannot be taken along: it borrows a part of another value, another closure captures it (an outer callback, for a `with` inside one), or a loop around the `with` declares it outside its body"))
        .with_note(format!("take it out of where it is first (`const {name} = c.field; c.field = null;`), or give `{pn}` a `clone()` method and store `{name}.clone()`")),
    );
}
