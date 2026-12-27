//! Variables a `with` callback written at the call takes along into the lock (super module
//! docs): one it only reads, that the function making the callback does not use afterwards, is
//! captured by move instead of by reference. The callback's environment is transferred when the
//! callback is made, before the lock is taken — a move where this task held the only reference
//! (count 1, checked at run time), a copy of only what is still shared — and dropped while the
//! lock is still held (velt_vir async_fn/sync.rs `mutex_with`). So every reference the variable
//! held is released under the lock, and a part of it the callback stores into the value
//! (`m.with((d) => run(d, commands))`, where `run` keeps an argument) needs no copy: the
//! region of such a capture is `MOVED` (`super::regions`), which crosses into the outside
//! state but not into the value. Without this, the whole variable was copied at each call
//! that might store a part of it, whatever the call then stored.
//!
//! A variable moves only when that is invisible to the program: a local declared by `let` /
//! `const` or a parameter the function owns; not in a cell; not captured by another closure;
//! not used after the callback (`super::later`); and, when the `with` is in a loop, declared in
//! that loop (each iteration has its own). A resource without `clone()` keeps its reference
//! capture (moving it would make a shared one panic in the transfer instead of being an
//! error). A callback that makes a closure or a promise keeps all of its captures as they are:
//! those could keep a moved part beyond the lock.
//!
//! One the callback changes under another name (`const u = it; u.n = 9`; written directly, its capture
//! is no reading one) keeps its reference: where something else holds the object, the transfer
//! would copy it, and the change be made to the copy (#7820). But what of it goes into the value
//! is a copy then, made at the store, and a change after it would be missing there: so only one
//! that isn't stored, as far as can be told, or that is changed before that ([`keeps`]).

use rustc_hash::FxHashSet;

use velt_common::Span;

use super::later::later_use;
use super::regions::{holds_shared, Regions};
use super::stores;
use super::summary::Summaries;
use super::values::Resolver;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, FnDef, LocalId, PassMode, Stmt, StmtKind as S};
use crate::visit::{self, VisitMut};

/// Make the captures of callback `c` (a literal written as `with`'s argument) that may move
/// into the lock moving ones (module docs); the capture locals (of `c`) that are moved, also
/// those `c` already took by move.
pub(super) fn into_lock(
    cx: &mut Ctx,
    s: &Summaries,
    res: &mut Resolver,
    c: DefId,
) -> FxHashSet<LocalId> {
    let mut moved = FxHashSet::default();
    let Some(f) = res.parent(cx, c) else {
        return moved;
    };
    if cx.scopes[cx.fn_info(c).module].is_std {
        return moved;
    }
    let at = cx.fn_info(c).span;
    let Some(Def::Fn(mut cb)) = cx.defs[c.0 as usize].take() else {
        return moved;
    };
    let mut makes = Makes { cx, found: false };
    visit::block(&mut cb.body.block, &mut makes);
    let keep_all = makes.found;
    let mut candidates = vec![];
    for (k, cap) in cb.captures.iter().enumerate() {
        if cap.mode == PassMode::Owned && !cap.share {
            moved.insert(cap.inner);
            continue;
        }
        let ty = cb.body.locals[cap.inner.0 as usize].ty;
        let worth = cap.mode == PassMode::Borrow
            && !cb.body.locals[cap.inner.0 as usize].boxed
            && cx.is_shared_value(ty)
            && !cx.is_string_value(ty)
            && !cx.owns_uncopyable(ty);
        if worth && !keep_all {
            candidates.push(k);
        }
    }
    let body = (!candidates.is_empty()).then(|| cb.clone());
    cx.defs[c.0 as usize] = Some(Def::Fn(cb));
    let mut take = vec![];
    for k in candidates {
        let Some(cb) = &body else { continue };
        let (outer, inner) = (cb.captures[k].outer, cb.captures[k].inner);
        if movable(cx, f, c, outer, at)
            && later_use(cx, f, outer, at).is_none()
            && !keeps(cx, s, res, (c, cb), inner)
        {
            take.push(k);
        }
    }
    if let Some(Def::Fn(cb)) = &mut cx.defs[c.0 as usize] {
        for k in take {
            let cap = &mut cb.captures[k];
            cap.mode = PassMode::Owned;
            cap.share = false;
            moved.insert(cap.inner);
        }
    }
    moved
}

/// Must capture `inner` of callback `c`, whose body is `cb`, stay a reference: the callback changes what it
/// reaches, and stores nothing of it into the value, or only after the last change?
fn keeps(
    cx: &mut Ctx,
    s: &Summaries,
    res: &mut Resolver,
    (c, cb): (DefId, &FnDef),
    inner: LocalId,
) -> bool {
    let changed = res.changes.of(cx, cb, inner);
    if changed.is_empty() {
        return false;
    }
    // Its result leaves the lock as a copy too.
    let ret = cx.fn_info(c).ret;
    if holds_shared(cx, ret) {
        return false;
    }
    let mut stored = entries(cx, s, res, (c, cb), inner);
    if stored.iter().any(|&(d, _)| d != c) {
        return false;
    }
    let Some(first) = stored.drain().map(|(_, at)| at.lo).min() else {
        return true;
    };
    let mut loops = Loops(vec![]);
    visit::block(&mut cb.body.block.clone(), &mut loops);
    let after = |at: &Span| at.hi > first;
    // (A loop that began before the first store and ends after it may come back to a change.)
    !changed.iter().any(after) && !loops.0.iter().any(|l| l.lo <= first && first < l.hi)
}

/// Where something that capture `inner` of callback `c` reaches goes into the value, were it a reference:
/// what may do so counts, as the stores of the lock's callbacks take it (`super::stores`).
fn entries(
    cx: &mut Ctx,
    s: &Summaries,
    res: &mut Resolver,
    (c, cb): (DefId, &FnDef),
    inner: LocalId,
) -> FxHashSet<(DefId, Span)> {
    let (bodies, resolved, named) = super::take_bodies(cx, res, c);
    let mut copy = bodies.clone();
    crate::body::lazy_std::put_bodies_back(cx, bodies);
    // The others that may be taken along: a store into one may be one into the value.
    let others = |k: &&crate::hir::Capture| k.inner != inner && k.mode != PassMode::BorrowMut;
    let moved = cb.captures.iter().filter(others).map(|k| k.inner).collect();
    let mut r = Regions::new(c, &mut copy, &moved);
    r.sums = s.sums.clone();
    (r.resolved, r.named) = (resolved, named);
    stores::grow(cx, &mut r, s, &mut copy);
    r.entered
}

/// The loops of a body.
struct Loops(Vec<Span>);

impl VisitMut for Loops {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::While { .. } | S::ForOf { .. } = &s.kind {
            self.0.push(s.span);
        }
    }
}

/// Can local `l` of `f` move into callback `c` (made at `at`)? A `let` / `const` local or an
/// owned parameter, not in a cell, captured by no other closure, and declared inside every
/// loop around `at`.
pub(super) fn movable(cx: &mut Ctx, f: DefId, c: DefId, l: LocalId, at: Span) -> bool {
    let Some(Def::Fn(mut body)) = cx.defs[f.0 as usize].take() else {
        return false;
    };
    let ok = movable_in(cx, &mut body, c, l, at);
    cx.defs[f.0 as usize] = Some(Def::Fn(body));
    ok
}

fn movable_in(cx: &Ctx, f: &mut FnDef, c: DefId, l: LocalId, at: Span) -> bool {
    if f.body.locals[l.0 as usize].boxed {
        return false;
    }
    let own_param = f.params[f.captures.len()..]
        .iter()
        .any(|p| p.local == l && p.mode == PassMode::Owned);
    let mut scan = Scan {
        cx,
        local: l,
        callback: c,
        declared: None,
        captured_elsewhere: false,
        loops: vec![],
    };
    visit::block(&mut f.body.block, &mut scan);
    let inside = |s: Span, o: Span| o.lo <= s.lo && s.hi <= o.hi;
    // A loop around the callback must declare the variable in its body: each iteration has its
    // own (one declared in a `for` header is the same variable for every iteration).
    let per_iteration = scan
        .loops
        .iter()
        .filter(|(lp, _)| inside(at, *lp))
        .all(|(_, body)| scan.declared.is_some_and(|d| inside(d, *body)));
    (scan.declared.is_some() || own_param) && !scan.captured_elsewhere && per_iteration
}

/// Where local `local` is declared, whether a closure other than the callback captures it, and
/// the loops of the body.
struct Scan<'a, 'm> {
    cx: &'a Ctx<'m>,
    local: LocalId,
    callback: DefId,
    /// The `let` / `const` statement declaring it.
    declared: Option<Span>,
    captured_elsewhere: bool,
    /// Each loop's span and its body's.
    loops: Vec<(Span, Span)>,
}

impl VisitMut for Scan<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        match &s.kind {
            S::Let { local, .. } if *local == self.local => self.declared = Some(s.span),
            S::While { body, .. } | S::ForOf { body, .. } => self.loops.push((s.span, body.span)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let E::Closure(n) = e.kind {
            if n != self.callback {
                if let Some(Def::Fn(g)) = &self.cx.defs[n.0 as usize] {
                    if g.captures.iter().any(|k| k.outer == self.local) {
                        self.captured_elsewhere = true;
                    }
                }
            }
        }
    }
}

/// Does a body make a closure or a promise?
struct Makes<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    found: bool,
}

impl VisitMut for Makes<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        if matches!(e.kind, E::Closure(_)) || self.cx.holds_promise(e.ty) {
            self.found = true;
        }
    }
}
