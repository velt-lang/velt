//! Where an async closure first waits (`super`'s module docs): the walk through its body that puts the copies there.

use velt_common::Span;

use super::{Not, Waits};
use crate::body::places::{is_path, is_place};
use crate::hir::{
    Arm, Block, Callee, Expr, ExprKind as E, Intrinsic, Lit, LocalId, Stmt, StmtKind as S, UseMode,
};
use crate::ownership::locked::regions::pat_locals;
use crate::ownership::locked::stores::{unshared, wrap};
use crate::visit_ref::{self, Visit};

/// A branch.
enum Part<'e> {
    Block(&'e mut Block),
    Expr(&'e mut Expr),
}

impl Waits<'_, '_> {
    /// Looks through `b`, where the variables `has` reach into the value. `sure`: nothing was copied yet, on any way.
    /// Whether all ways through `b` have the copy at its end.
    pub(super) fn block(&mut self, b: &mut Block, mut has: Vec<LocalId>, sure: bool) -> bool {
        let mut sure = sure;
        let mut i = 0;
        while i < b.stmts.len() {
            if self.waits(|v| visit_ref::stmt(&b.stmts[i], v)) {
                match self.stmt(&mut b.stmts[i], &has, sure) {
                    Some(true) => return true,
                    Some(false) => sure = false,
                    None => {
                        let at = b.stmts[i].span;
                        let copies = self.copies(at, at.lo, &has, sure);
                        b.stmts.splice(i..i, copies);
                        return true;
                    }
                }
            }
            self.declares(&b.stmts[i], &mut has);
            i += 1;
        }
        match b.value.as_deref_mut() {
            Some(e) if self.waits(|v| visit_ref::expr(e, v)) => self.here(e, &has, sure),
            _ => false,
        }
    }

    /// Makes the copy in `s`, which waits: whether it is made on all ways. None when it can't be made there (an iterator
    /// that a loop has in a variable of its own).
    fn stmt(&mut self, s: &mut Stmt, has: &[LocalId], sure: bool) -> Option<bool> {
        let whole = s.clone();
        let done = self.unless_none(|w| w.in_stmt(s, has, sure));
        if done.is_none() {
            *s = whole;
        }
        done
    }

    /// The same in expression `e`.
    fn expr(&mut self, e: &mut Expr, has: &[LocalId], sure: bool) -> Option<bool> {
        let whole = e.clone();
        let done = self.unless_none(|w| w.in_expr(e, has, sure));
        if done.is_none() {
            *e = whole;
        }
        done
    }

    /// Makes the copy in `e`, which waits, or before all of it.
    fn here(&mut self, e: &mut Expr, has: &[LocalId], sure: bool) -> bool {
        self.expr(e, has, sure).unwrap_or_else(|| {
            let stmts = self.copies(e.span, e.span.lo, has, sure);
            before(e, stmts);
            true
        })
    }

    /// What `f` gives; None when the whole closure is to have its copy by that. Then it is as before.
    fn unless_none(&mut self, f: impl FnOnce(&mut Self) -> Option<bool>) -> Option<bool> {
        let (not, points, copied) = (self.not, self.points.len(), self.copied);
        let done = f(self).filter(|_| not.is_some() || self.not != Some(Not::Whole));
        if done.is_none() {
            self.points.truncate(points);
            (self.not, self.copied) = (not, copied);
        }
        done
    }

    fn in_stmt(&mut self, s: &mut Stmt, has: &[LocalId], sure: bool) -> Option<bool> {
        let at = s.span;
        Some(match &mut s.kind {
            S::Let { init: Some(e), .. } | S::Expr(e) | S::Return(Some(e)) => {
                return self.expr(e, has, sure)
            }
            S::LetPat { init, .. } => return self.expr(init, has, sure),
            S::If { cond, then, els } => {
                if self.waits(|v| visit_ref::expr(cond, v)) && self.expr(cond, has, sure)? {
                    return Some(true);
                }
                let mut of = vec![Part::Block(then)];
                of.extend(els.as_deref_mut().map(Part::Block));
                let whole = of.len() == 2;
                self.branches(of, has) && whole
            }
            S::Block(b) => self.block(b, has.to_vec(), sure),
            // (A `catch` may come from before the copy or after it.)
            S::Try {
                body,
                catch,
                finally,
            } => {
                let a = self.block(body, has.to_vec(), false);
                let b = (catch.as_mut()).is_none_or(|(_, b)| self.block(b, has.to_vec(), false));
                let c = (finally.as_mut()).is_some_and(|b| self.block(b, has.to_vec(), false));
                a && b && catch.is_some() || c
            }
            // A `switch` with a `break` in it: it goes round once.
            S::While {
                cond, body, step, ..
            } if step.is_none() && once(cond, body) => {
                self.block(body, has.to_vec(), false);
                false
            }
            S::While {
                cond, body, step, ..
            } => {
                let step = step.as_deref();
                if self.waits(|v| visit_ref::expr(cond, v))
                    || step.is_some_and(|e| self.waits(|v| visit_ref::expr(e, v)))
                {
                    return None;
                }
                self.round(at, body, has);
                false
            }
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                let mut ls = vec![];
                pat_locals(binding, &mut ls);
                if self.of_value(iter)
                    || ls.iter().any(|l| self.reaches(*l))
                    || self.waits(|v| visit_ref::expr(iter, v))
                {
                    return None;
                }
                self.round(at, body, has);
                false
            }
            _ => return None,
        })
    }

    /// Of these branches one is run. Whether each makes the copy.
    fn branches(&mut self, of: Vec<Part>, has: &[LocalId]) -> bool {
        let spans: Vec<Span> = (of.iter())
            .map(|p| match p {
                Part::Block(b) => b.span,
                Part::Expr(e) => e.span,
            })
            .collect();
        let mut all = true;
        for (i, part) in of.into_iter().enumerate() {
            let (n, m) = (self.points.len(), self.beside.len());
            let others = spans.iter().enumerate().filter(|(j, _)| *j != i);
            let others: Vec<Span> = others.map(|(_, s)| *s).collect();
            // (The next turn of a loop may go another way.)
            if self.round.is_none() {
                self.beside.extend(&others);
            }
            let block = match part {
                Part::Block(b) => Ok(b),
                Part::Expr(Expr {
                    kind: E::Block(b), ..
                }) => Ok(b),
                Part::Expr(e) => Err(e),
            };
            let (done, leaves) = match block {
                Ok(b) => {
                    let last = b.stmts.last().map(|s| &s.kind);
                    let leaves = matches!(last, Some(S::Return(_)));
                    (self.block(b, has.to_vec(), false), leaves)
                }
                Err(e) => {
                    let waits = self.waits(|v| visit_ref::expr(e, v));
                    (waits && self.here(e, has, false), false)
                }
            };
            all &= done || leaves;
            self.beside.truncate(m);
            if self.round.is_some() {
                continue;
            }
            for p in &mut self.points[n..] {
                p.not.extend(&others);
                if leaves {
                    p.until = p.until.min(spans[i].hi);
                }
            }
        }
        all
    }

    /// Looks into the `body` of the loop at `at`.
    fn round(&mut self, at: Span, body: &mut Block, has: &[LocalId]) {
        let outer = self.round;
        self.round = outer.or(Some(at));
        self.block(body, has.to_vec(), false);
        self.round = outer;
    }

    fn in_expr(&mut self, e: &mut Expr, has: &[LocalId], sure: bool) -> Option<bool> {
        match &mut e.kind {
            E::Await(x) => {
                let waits = self.waits(|v| visit_ref::expr(x, v));
                if waits && self.expr(x, has, sure)? {
                    return Some(true);
                }
                self.awaited(x, has, sure && !waits)
            }
            E::WrapSome(x) | E::Cast(x) | E::Upcast(x) | E::Unary { expr: x, .. } => {
                self.expr(x, has, sure)
            }
            E::Assign { place, value } if matches!(place.kind, E::Local(l, _) if !has.contains(&l)) => {
                self.expr(value, has, sure)
            }
            E::Logical { lhs, rhs, .. } => {
                if self.waits(|v| visit_ref::expr(lhs, v)) && self.expr(lhs, has, sure)? {
                    return Some(true);
                }
                self.branches(vec![Part::Expr(rhs)], has);
                Some(false)
            }
            E::If { cond, then, els } => {
                if self.waits(|v| visit_ref::expr(cond, v)) && self.expr(cond, has, sure)? {
                    return Some(true);
                }
                Some(self.branches(vec![Part::Expr(then), Part::Expr(els)], has))
            }
            E::Match { scrutinee, arms } => self.in_match(scrutinee, arms, has, sure),
            E::Block(b) => Some(self.block(b, has.to_vec(), sure)),
            E::Binary { lhs, rhs, .. } => self.in_order([&mut **lhs, &mut **rhs], has, sure),
            E::ArrayLit(args) | E::Tuple(args) => self.in_order(args.iter_mut(), has, sure),
            E::Call { .. } | E::New { .. } => self.in_call(e, has, sure),
            _ => None,
        }
    }

    fn in_match(
        &mut self,
        on: &mut Expr,
        arms: &mut [Arm],
        has: &[LocalId],
        sure: bool,
    ) -> Option<bool> {
        if self.waits(|v| visit_ref::expr(on, v)) && self.expr(on, has, sure)? {
            return Some(true);
        }
        for a in &*arms {
            let mut ls = vec![];
            pat_locals(&a.pat, &mut ls);
            let guard = a.guard.as_deref();
            if ls.iter().any(|l| self.reaches(*l))
                || guard.is_some_and(|g| self.waits(|v| visit_ref::expr(g, v)))
            {
                return None;
            }
        }
        let of = arms.iter_mut().map(|a| Part::Expr(&mut a.body));
        Some(self.branches(of.collect(), has))
    }

    /// What `await` waits for, `x`, and then the copy.
    fn awaited(&mut self, x: &mut Expr, has: &[LocalId], sure: bool) -> Option<bool> {
        let at = x.span;
        if is_place(x) {
            // A promise in a variable. (Else it is of the value.)
            if self.of_value(x) || !matches!(x.kind, E::Local(l, _) if self.promise(l)) {
                return None;
            }
            let E::Local(_, mode) = x.kind else {
                return None;
            };
            if mode != UseMode::Move {
                wrap(x, Intrinsic::Share);
            }
        }
        let first = self.hoisted("<awaited>", x);
        let mut stmts = vec![first];
        stmts.extend(self.copies(at, at.hi, has, sure));
        before(x, stmts);
        Some(true)
    }

    /// `e` in a variable of its own, which takes its place.
    fn hoisted(&mut self, name: &str, e: &mut Expr) -> Stmt {
        let l = self.new_local(name, e.ty);
        let mode = match self.cx.is_copy(e.ty) {
            true => UseMode::Copy,
            false => UseMode::Move,
        };
        let span = e.span;
        let init = Some(std::mem::replace(e, self.local(l, span, mode)));
        Stmt {
            kind: S::Let { local: l, init },
            span,
        }
    }

    /// In a call or `new`.
    fn in_call(&mut self, e: &mut Expr, has: &[LocalId], sure: bool) -> Option<bool> {
        let at = e.span;
        let itself = self.starts(e);
        let (callee, args) = match &mut e.kind {
            E::Call { callee, args } => (Some(callee), args),
            E::New { args, .. } => (None, args),
            _ => return None,
        };
        if let Some(Callee::Indirect(f)) = callee {
            if !matches!(unshared(f).kind, E::Local(l, _) if !has.contains(&l)) {
                return None;
            }
        }
        // (These take a call as it is.)
        let whole = [
            Intrinsic::Spawn,
            Intrinsic::SpawnHandled,
            Intrinsic::GeneratorEmbed,
        ];
        if matches!(callee, Some(Callee::Intrinsic(i)) if whole.contains(i)) {
            return None;
        }
        if args.iter().any(|a| self.waits(|v| visit_ref::expr(a, v))) {
            let done = self.in_order(args.iter_mut(), has, sure);
            return done.filter(|all| *all || !itself);
        }
        // It starts something itself.
        let mut stmts = vec![];
        let mut early = vec![];
        if args.iter().any(has_effects) {
            for a in args.iter_mut() {
                if self.cx.is_copy(a.ty) {
                    early.push(a.span);
                    stmts.push(self.hoisted("<given>", a));
                } else if !is_path(unshared(a)) {
                    return None;
                }
            }
        }
        let n = self.points.len();
        stmts.extend(self.copies(at, at.lo, has, sure));
        if self.round.is_none() {
            self.points[n].not.extend(early);
        }
        before(e, stmts);
        Some(true)
    }

    /// In `es`, evaluated one after the other. What one that waits finds evaluated is nothing of the value.
    fn in_order<'e>(
        &mut self,
        es: impl IntoIterator<Item = &'e mut Expr>,
        has: &[LocalId],
        sure: bool,
    ) -> Option<bool> {
        let (mut kept, mut sure) = (false, sure);
        for e in es {
            if self.waits(|v| visit_ref::expr(e, v)) {
                if kept || self.expr(e, has, sure)? {
                    return (!kept).then_some(true);
                }
                sure = false;
            }
            kept |= !self.cx.is_copy(e.ty) && (self.of_value(e) || self.reads_string(e));
        }
        Some(false)
    }

    /// May `e` be a string that something has?
    fn reads_string(&mut self, e: &Expr) -> bool {
        let mut found = false;
        visit_ref::exprs_in(e, &mut |x| {
            let part = is_place(x) && !matches!(x.kind, E::Local(..));
            found |= part && self.cx.is_string_value(x.ty);
        });
        found
    }
}

/// `stmts` go before `e`.
fn before(e: &mut Expr, stmts: Vec<Stmt>) {
    let (ty, span) = (e.ty, e.span);
    let unit = Expr {
        kind: E::Lit(Lit::Unit),
        ty,
        span,
    };
    let value = Some(Box::new(std::mem::replace(e, unit)));
    e.kind = E::Block(Block { stmts, value, span });
}

/// Does evaluating `e` change something?
fn has_effects(e: &Expr) -> bool {
    let mut found = false;
    visit_ref::exprs_in(e, &mut |x| {
        found |= match &x.kind {
            E::Assign { .. } | E::CompoundAssign { .. } | E::New { .. } => true,
            E::Call { callee, .. } => !matches!(callee, Callee::Intrinsic(Intrinsic::Share)),
            _ => false,
        };
    });
    found
}

/// Is this what a `switch` with a `break` in it is: `while (true) { …; break; }`, without a `continue` of it?
fn once(cond: &Expr, body: &Block) -> bool {
    struct Again(bool);
    impl Visit for Again {
        fn stmt(&mut self, s: &Stmt) {
            self.0 |= matches!(s.kind, S::Continue(_));
        }
    }
    let mut again = Again(false);
    visit_ref::block(body, &mut again);
    let last = body.stmts.last().map(|s| &s.kind);
    matches!(cond.kind, E::Lit(Lit::Bool(true))) && matches!(last, Some(S::Break(_))) && !again.0
}
