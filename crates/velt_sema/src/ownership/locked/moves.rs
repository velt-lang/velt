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
//! error). So does a variable of which the callback only calls a function (`f()`, `job.run()`) or
//! hands one on to code that can't store it in the value (`twice(f)`): in a transfer a closure that
//! changes what it captured would be one that leaves its task. A callback that makes a closure or a
//! promise keeps all of its captures as they are: those could keep a moved part beyond the lock.
//! And one the callback changes moves only where it does so after storing it into the value
//! (`super::changed`; a closure that an array's method runs, `v.items.forEach(…)`, doesn't count
//! there), as it does at an `RwLock`'s `write`, which takes nothing else along but
//! resources (`super::resources`).

use rustc_hash::FxHashSet;

use velt_common::Span;

use super::changed::{self, Does, Missed};
use super::later::{later_use, refuses_later_use};
use super::summary::Summaries;
use super::taken_in::may_reach;
use super::values::Resolver;
use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Capture, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, Stmt,
    StmtKind as S, TyId, TyKind,
};
use crate::visit::{self, VisitMut};

/// Make the captures of callback `c` (a literal written as `with`'s argument) that may move
/// into the lock moving ones (module docs); the capture locals (of `c`) that are moved, also
/// those `c` already took by move, and the variables of which one object misses a change.
/// `at_write`: `c` is an `RwLock`'s `write` callback.
pub(super) fn into_lock(
    cx: &mut Ctx,
    sums: &Summaries,
    res: &mut Resolver,
    c: DefId,
    at_write: bool,
) -> (FxHashSet<LocalId>, Vec<Missed>) {
    let mut moved = FxHashSet::default();
    let mut missed = vec![];
    let Some(f) = res.parent(cx, c) else {
        return (moved, missed);
    };
    if cx.scopes[cx.fn_info(c).module].is_std {
        return (moved, missed);
    }
    let at = cx.fn_info(c).span;
    let Some(Def::Fn(mut cb)) = cx.defs[c.0 as usize].take() else {
        return (moved, missed);
    };
    let mut makes = Makes {
        cx,
        run: FxHashSet::default(),
        found: false,
        all: false,
    };
    visit::block(&mut cb.body.block, &mut makes);
    let (keep_all, keep_changed) = (makes.all, makes.found);
    let mut candidates = vec![];
    for (k, cap) in cb.captures.iter().enumerate() {
        if cap.mode == PassMode::Owned && !cap.share {
            moved.insert(cap.inner);
            continue;
        }
        let ty = cb.body.locals[cap.inner.0 as usize].ty;
        let worth = matches!(cap.mode, PassMode::Borrow | PassMode::BorrowMut)
            && !cb.body.locals[cap.inner.0 as usize].boxed
            && cx.is_shared_value(ty)
            && !cx.is_string_value(ty)
            && !cx.owns_uncopyable(ty);
        if worth {
            candidates.push(k);
        }
    }
    candidates.retain(|&k| {
        let l = cb.captures[k].inner;
        !only_called(cx, sums, &mut cb, l)
    });
    let body = (!candidates.is_empty()).then(|| cb.clone());
    cx.defs[c.0 as usize] = Some(Def::Fn(cb));
    let mut take = vec![];
    for k in candidates {
        let Some(cb) = &body else { continue };
        let Capture {
            outer, inner, mode, ..
        } = cb.captures[k];
        if later_use(cx, f, outer, at).is_some() {
            // Refused (`super::later`), but for an object of plain fields: that is copied, and may miss a change.
            let ty = cb.body.locals[inner.0 as usize].ty;
            let does = (!refuses_later_use(cx, sums, ty))
                .then(|| changed::does(cx, sums, res, (c, cb), inner));
            if let Some(Does::ChangesStored(Some(after))) = does {
                missed.push((outer, after));
            }
            continue;
        }
        let can = !keep_changed && movable(cx, f, c, outer, at);
        match changed::does(cx, sums, res, (c, cb), inner) {
            Does::Reads if can && !keep_all && !at_write && mode == PassMode::Borrow => {
                // (Taken along it is a copy where something else holds it, which misses what the callback changes
                // through that: `box.n.id = 1;`.)
                if !(others_reach(cx, cb, k) && changed::given(cx, f, outer, at)) {
                    take.push(k)
                }
            }
            Does::Reads | Does::Changes => {}
            Does::ChangesStored(after) => {
                let given = changed::given(cx, f, outer, at);
                // One that it assigns (`it = v.items[0]`) would be given a part of the value.
                let whole = mode == PassMode::BorrowMut && changed::assigned(cb, inner);
                // (Held elsewhere too, one of the two misses the change: as before.)
                let as_before = !at_write && mode == PassMode::Borrow;
                let takes = can && !whole && (!given || as_before);
                if takes {
                    take.push(k);
                }
                if let (Some(after), true) = (after, given || !takes) {
                    missed.push((outer, after));
                }
            }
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
    (moved, missed)
}

/// May another capture of `cb` reach what its capture `k` is, or call a function that does?
fn others_reach(cx: &mut Ctx, cb: &FnDef, k: usize) -> bool {
    let ty = |c: &Capture| cb.body.locals[c.inner.0 as usize].ty;
    let of = ty(&cb.captures[k]);
    let others = cb.captures.iter().enumerate().filter(|(i, _)| *i != k);
    let types: Vec<TyId> = others.map(|(_, c)| ty(c)).collect();
    (types.into_iter()).any(|t| may_reach(cx, t, of, &mut FxHashSet::default()))
}

/// Does `f` nothing else with local `l` than call it, or a function in it, by this name or by one
/// it gives it (`const g = job.run; g();`), and hand it on where it can't get into the lock's value?
fn only_called(cx: &mut Ctx, sums: &Summaries, f: &mut FnDef, l: LocalId) -> bool {
    struct Uses<'a, 'm> {
        cx: &'a mut Ctx<'m>,
        sums: &'a Summaries,
        /// The variables of the callback that are of the code around it.
        outside: FxHashSet<LocalId>,
        names: FxHashSet<LocalId>,
        /// A name more was found.
        more: bool,
        all: usize,
        /// The uses that are a call, or give it a name.
        known: usize,
    }
    impl Uses<'_, '_> {
        /// Is `e` a place in one of the names, or another reference to what is there?
        fn holds(&self, e: &Expr) -> bool {
            match &e.kind {
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } => args.iter().all(|a| self.holds(a)),
                _ => place_root(e).is_some_and(|l| self.names.contains(&l)),
            }
        }

        /// Can a call of `callee` not store its argument `i` in the lock's value, nor give it back? It
        /// reaches the value only by another argument; what one called by name does with them is known.
        fn stays_outside(&mut self, callee: &Callee, args: &[Expr], i: usize, ret: TyId) -> bool {
            if self.cx.is_shared_value(ret) {
                return false;
            }
            let known = match callee {
                Callee::Def(d, _) => self.sums.sums.get(d),
                _ => None,
            };
            if known.is_some_and(|s| !s.flows.iter().any(|(from, _)| *from == i)) {
                return true;
            }
            // A function of the value's own can keep what it is given.
            if let Callee::Indirect(g) = callee {
                if !place_root(g).is_some_and(|l| self.outside.contains(&l)) {
                    return false;
                }
            }
            args.iter().all(|a| {
                !self.cx.is_shared_value(a.ty)
                    || matches!(a.kind, E::FnRef(..))
                    || place_root(a).is_some_and(|l| self.outside.contains(&l))
                    || self.holds(a)
            })
        }
    }
    impl VisitMut for Uses<'_, '_> {
        fn stmt(&mut self, s: &mut Stmt) {
            if let S::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                if self.holds(e) {
                    self.known += 1;
                    self.more |= self.names.insert(*local);
                }
            }
        }
        fn expr(&mut self, e: &mut Expr) {
            match &e.kind {
                E::Local(l, _) if self.names.contains(l) => self.all += 1,
                E::Call {
                    callee: Callee::Indirect(g),
                    ..
                } if self.holds(g) => self.known += 1,
                _ => {}
            }
            let E::Call { callee, args } = &e.kind else {
                return;
            };
            if matches!(callee, Callee::Intrinsic(Intrinsic::Share)) {
                return;
            }
            for (i, a) in args.iter().enumerate() {
                let function = matches!(self.cx.ty.kind(a.ty), TyKind::FnPtr { .. });
                if function && self.holds(a) && self.stays_outside(callee, args, i, e.ty) {
                    self.known += 1;
                }
            }
        }
    }
    let mut uses = Uses {
        cx,
        sums,
        outside: f.captures.iter().map(|c| c.inner).collect(),
        names: FxHashSet::from_iter([l]),
        more: true,
        all: 0,
        known: 0,
    };
    // Again with each name found: it is used where the walk has been.
    while std::mem::take(&mut uses.more) {
        (uses.all, uses.known) = (0, 0);
        visit::block(&mut f.body.block, &mut uses);
    }
    uses.all == uses.known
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

/// Does a body make a closure or a promise? One that a method of an array
/// calls while it runs (`v.items.forEach((x) => …)`) isn't counted, but in `all`.
struct Makes<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    /// The closures given to such a method.
    run: FxHashSet<DefId>,
    found: bool,
    all: bool,
}

impl Makes<'_, '_> {
    /// The closures among `args` that the call of `callee` runs, and keeps none of.
    fn runs(&mut self, callee: &Callee, args: &[Expr]) {
        let of_std = match callee {
            Callee::Intrinsic(_) => true,
            Callee::Def(g, _) => self.cx.scopes[self.cx.fn_info(*g).module].is_std,
            _ => false,
        };
        let Some(recv) = args.first() else { return };
        let array = crate::body::expr::object_builtins::is_array_ty(self.cx, recv.ty);
        if !of_std || !array || self.cx.holds_fn(recv.ty) {
            return;
        }
        for a in &args[1..] {
            if let E::Closure(n) = a.kind {
                if !self.cx.fn_info(n).is_async {
                    self.run.insert(n);
                }
            }
        }
    }
}

impl VisitMut for Makes<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Call { callee, args } => self.runs(callee, args),
            E::Closure(n) => {
                self.all = true;
                self.found |= !self.run.contains(n);
            }
            _ => {}
        }
        if self.cx.holds_promise(e.ty) {
            (self.all, self.found) = (true, true);
        }
    }
}
