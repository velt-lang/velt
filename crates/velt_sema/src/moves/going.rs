//! What a function is done with where it gives a call to `spawn`: `spawn(run(1))` with
//! `run = async (n) => c.inc() + n`, and `c` on no path used again. The closure `run` has a share of
//! `c`; the variable's own would make what `c` holds look held by the task that made it, though
//! nothing here names it again (std's transfer_watch.velt), until the block ends.
//!
//! So a `spawn` softly moves every variable in scope, under the span of the call it is given, after
//! all operands are evaluated: a use on any path after it (another branch, the next round of a loop, a
//! `catch` or `finally`), or an operand that still has it, takes that back, as for any soft move. What
//! is left is `FnDef::let_go`, which lowering releases as it hands the call over (velt_vir drops.rs
//! `let_go_now`).
//!
//! A variable something may still refer to without naming it stays: one a loop goes through, one a
//! closure borrows, and one with a name bound by reference into it, unless that goes too
//! ([`with_names`]). So does a `using` one, and one an argument of the call may lie in. (The function
//! called is taken out of what holds it first.)
//!
//! One that closures share lives in a cell, which nothing moves: it keeps that to the end of its block,
//! and the transfer is only told that this function is done with it (`xferDone`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::expr::outer_mode;
use super::keeps::borrowed_root;
use super::state::{Flow, MoveKind, State};
use super::Moves;
use crate::hir::{
    Callee, Expr, ExprKind as E, LocalId, PassMode, Pat, PatKind, Stmt, StmtKind as S, UseMode,
};
use crate::ownership::derived::pat_locals;
use crate::visit_ref::{self, Visit};

/// The variables of a body that something may refer to without naming them, gathered at its first
/// `spawn`.
#[derive(Default)]
pub(super) struct Pinned {
    locals: FxHashSet<LocalId>,
    /// The names bound by reference into each variable.
    names: FxHashMap<LocalId, Vec<LocalId>>,
    /// The closures the body makes.
    made: Vec<crate::hir::DefId>,
}

fn binds_by_ref(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Binding(_, m) => matches!(m, UseMode::Borrow | UseMode::BorrowMut),
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) => ps.iter().any(binds_by_ref),
        PatKind::Adt { fields } => fields.iter().any(|(_, p)| binds_by_ref(p)),
        PatKind::Array { elems, .. } => elems.iter().any(binds_by_ref),
        PatKind::Some(p) => binds_by_ref(p),
        _ => false,
    }
}

impl Pinned {
    fn pin(&mut self, e: &Expr) {
        self.locals.extend(borrowed_root(e).map(|k| k.local));
    }

    /// `names` may refer to the place `e` from now on.
    fn named(&mut self, e: &Expr, names: impl IntoIterator<Item = LocalId>) {
        if let Some(k) = borrowed_root(e) {
            self.names.entry(k.local).or_default().extend(names);
        }
    }
}

impl Visit for Pinned {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            // (`LocalDef::cursor`.)
            S::Let {
                local,
                init: Some(init),
            } if outer_mode(init) == UseMode::Borrow => self.named(init, [*local]),
            S::LetPat { pat, init } if binds_by_ref(pat) => self.named(init, pat_locals(pat)),
            S::ForOf { iter, .. } => self.pin(iter),
            // Each round has variables of its own, made from the last one's (velt_vir loop_cells.rs).
            S::Block(b) => (self.locals).extend(
                crate::for_head::for_head(b)
                    .into_iter()
                    .flat_map(|h| h.lets),
            ),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Closure(d) => self.made.push(*d),
            E::Match { scrutinee, arms } if arms.iter().any(|a| binds_by_ref(&a.pat)) => {
                self.pin(scrutinee)
            }
            E::Assign { value, .. } if outer_mode(value) == UseMode::Borrow => self.pin(value),
            _ => {}
        }
    }
}

/// The locals an expression names.
struct Named(FxHashSet<LocalId>);

impl Visit for Named {
    fn local(&mut self, l: LocalId) {
        self.0.insert(l);
    }
}

/// What each `spawn` of a function lets go of, before the cells are known.
#[derive(Default)]
pub(crate) struct Going {
    pub list: Vec<(Span, LocalId)>,
    /// The names bound by reference into those.
    pub names: Vec<((Span, LocalId), Vec<LocalId>)>,
    /// The variables that the pass knew to live in a cell from the start: it saw their uses as such
    /// ([`Moves::cell_used`]).
    pub known_cells: FxHashSet<LocalId>,
}

impl Going {
    /// The list, once `locals` say which live in a cell: one that is found to later isn't in it.
    pub fn settled(mut self, locals: &[crate::hir::LocalDef]) -> Vec<(Span, LocalId)> {
        let late = |l: LocalId| locals[l.0 as usize].boxed && !self.known_cells.contains(&l);
        self.list.retain(|x| !late(x.1));
        with_names(&mut self.list, &self.names);
        self.list
    }
}

/// Takes out of `list` the variables with a name bound by reference into them that is used after the
/// `spawn`: `names` has those in scope there.
fn with_names(list: &mut Vec<(Span, LocalId)>, names: &[((Span, LocalId), Vec<LocalId>)]) {
    loop {
        let all: FxHashSet<(Span, LocalId)> = list.iter().copied().collect();
        let stays = |x: &(Span, LocalId)| {
            (names.iter()).any(|(of, by)| of == x && by.iter().any(|n| !all.contains(&(x.0, *n))))
        };
        list.retain(|x| !stays(x));
        if list.len() == all.len() {
            return;
        }
    }
}

impl Moves<'_> {
    fn pinned(&self) -> Pinned {
        let mut p = Pinned::default();
        visit_ref::block(self.body, &mut p);
        for d in &p.made {
            let caps = self.captures.get(d).into_iter().flatten();
            let lent = caps.filter(|c| matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut));
            p.locals.extend(lent.map(|c| c.outer));
        }
        p
    }

    /// `p`, a call, is given to `spawn` here, its operands evaluated.
    pub(super) fn lets_go(&mut self, p: &Expr, st: &mut Flow) {
        let E::Call { args, .. } = &p.kind else {
            return;
        };
        if st.is_none() {
            return;
        }
        if self.pinned.is_none() {
            self.pinned = Some(self.pinned());
        }
        let Some(pinned) = &self.pinned else { return };
        // A plain value that is worked out is one by then; any other argument, also a plain part of
        // a variable (`run(h.n)`), may lie in one it names.
        let done = |x: &Expr| {
            let by_code = |c: &Callee| matches!(c, Callee::Def(..) | Callee::Indirect(_));
            self.plain.contains(&x.ty)
                && match &x.kind {
                    E::Lit(_) | E::Binary { .. } => true,
                    E::Call { callee, .. } => by_code(callee),
                    _ => false,
                }
        };
        let mut given = Named(FxHashSet::default());
        for x in args.iter().filter(|x| !done(x)) {
            visit_ref::expr(x, &mut given);
        }
        // (One whose block is over is gone.)
        let open: FxHashSet<usize> = self.open.iter().flatten().copied().collect();
        let mut done: Vec<usize> = (0..self.params).chain(open.iter().copied()).collect();
        done.sort_unstable();
        done.dedup();
        done.retain(|&i| {
            let l = LocalId(i as u32);
            (self.shared[i] || self.known_cells.contains(&l))
                // (Declared after the `spawn`, there is nothing to let go of yet.)
                && !self.ahead.contains(&i)
                // (Nor of one captured before it is assigned.)
                && !self.late[i]
                && !pinned.locals.contains(&l)
                && !given.0.contains(&l)
                && !self.own_captures.contains(&l)
                && !self.using.get(i).copied().unwrap_or_default()
        });
        let Some(s) = st else { return };
        for i in done {
            // (Whole and moved: by a closure, which shares it where another path uses it. In parts: a
            // later use of what is left must not be taken for one of a part that is gone for good.)
            let gone = |s: &State| s.moved_at(i).iter().any(|(_, k)| *k != MoveKind::Soft);
            if s.is_uninit(i) || s.overlaps(i, &[]) && !s.is_moved(i) && gone(s) {
                continue;
            }
            self.soft.insert(p.span);
            self.spawned.insert(p.span);
            s.mark_moved(i, &[], p.span, MoveKind::Soft);
            if self.report {
                let at = (p.span, LocalId(i as u32));
                self.let_go.push(at);
                if let Some(names) = pinned.names.get(&at.1) {
                    let names = names.iter().filter(|n| open.contains(&(n.0 as usize)));
                    self.names.push((at, names.copied().collect()));
                }
            }
        }
    }

    /// A use of local `l`, which lives in a cell: such a one is never moved, so its marks go
    /// (`use_path`), but it isn't one that a `spawn` before this is done with.
    pub(super) fn cell_used(&mut self, l: LocalId, st: &State) {
        if self.report {
            let marks = st.moved_at(l.0 as usize).iter().map(|(at, _)| *at);
            let marks = marks.filter(|at| self.spawned.contains(at));
            self.reused.extend(marks.map(|at| (at, l)));
        }
    }

    /// The function `f` is called now, its arguments evaluated. It was read before them, in place: a
    /// `spawn` in one doesn't let go of it (`f(await spawn(run(1)))`).
    pub(super) fn called(&mut self, f: &Expr, st: &mut Flow) {
        let (Some(k), Some(s)) = (borrowed_root(f), st.as_ref()) else {
            return;
        };
        let mut at = s.moved_at(k.local.0 as usize).iter();
        if at.any(|(at, _)| self.spawned.contains(at)) {
            self.use_path(k.local, &k.path, UseMode::Borrow, k.span, st, false);
        }
    }
}
