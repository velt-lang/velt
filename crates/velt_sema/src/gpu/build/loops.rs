//! Loops that count: `for (let k = 0; k < 3; k++)` inside a function. The variable is a whole number
//! from 0 however it is declared, so a `number` is a `u32` there, as the number of the run is
//! ([`super::split`]); and below a constant it says which elements `xs[i * 3 + k]` are
//! ([`super::own`]).

use super::split::{bare, counted, for_parts, is_local, For};
use super::{Builder, Slot, R};
use crate::gpu::ir::{BinOp, Expr, Lit, Place, StmtKind, Ty, VarId};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, LocalId};

/// The variable of a loop that counts up by one and changes it nowhere else.
#[derive(Clone, Copy, Debug)]
pub(super) struct Count {
    /// Of a type no graphics card has: `let k = 0`.
    pub wide: bool,
    /// The largest number it is in the loop's body, when that is known.
    pub most: Option<u32>,
}

/// No array has more elements of 4 bytes there.
const MOST_ELEMENTS: u32 = 1 << 30;

impl Builder<'_, '_> {
    /// Notes the variable of `s` when it is such a loop.
    pub(super) fn note_count(&mut self, s: &hir::Stmt) {
        let Some(f) = for_parts(self.cx, s) else {
            return;
        };
        let init = f.lets.iter().find_map(|l| match &l.kind {
            hir::StmtKind::Let { local, init } if *local == f.local => init.as_ref(),
            _ => None,
        });
        let starts = init.is_some_and(|e| self.start(e).is_some());
        let Some((op, rhs)) = self.limit(f.cond, f.local).filter(|_| starts) else {
            return;
        };
        let limit = self.value(rhs).and_then(super::constant::Value::whole);
        let most = match (op, limit) {
            // Where there is no turn it is no matter what holds in one.
            (hir::BinOp::Lt, Some(n)) => (n - 1).max(0),
            (hir::BinOp::LtEq, Some(n)) => n.max(0),
            (hir::BinOp::Lt, None) if reads_length(self.cx, rhs) => i128::from(MOST_ELEMENTS),
            // Up to a whole number the card has, which a `u32` that counts never passes.
            (hir::BinOp::Lt, None) if self.is_whole(rhs) => -1,
            _ => return,
        };
        let most = u32::try_from(most).ok().filter(|n| *n < 1 << 31);
        if (limit.is_some() && most.is_none()) || changes(&f, f.local) {
            return;
        }
        let ty = self.f.locals[f.local.0 as usize].ty;
        let wide = match self.plain_ty(ty) {
            Some(t) if t.is_int() => false,
            None if super::expr::keeps_whole(self.cx, ty) => true,
            _ => return,
        };
        self.f.counts.insert(f.local, Count { wide, most });
    }

    /// `e` as what such a loop starts with: a whole number from 0, or what a loop around it counts with.
    fn start(&mut self, e: &hir::Expr) -> Option<Expr> {
        match &bare(self.cx, e).kind {
            H::Local(l, _) => self.wide_var(*l).map(Expr::Var),
            _ => {
                let n = self.value(e)?.whole()?;
                Some(Expr::Lit(Lit::U32(n.try_into().ok()?)))
            }
        }
    }

    /// `k < 3` in the condition `e`, by itself or beside others that have to hold too.
    fn limit<'e>(&self, e: &'e hir::Expr, k: LocalId) -> Option<(hir::BinOp, &'e hir::Expr)> {
        match &e.kind {
            H::Binary { op, lhs, rhs } if is_local(self.cx, lhs, k) => Some((*op, rhs)),
            H::Logical {
                op: hir::LogicOp::And,
                lhs,
                rhs,
            } => self.limit(lhs, k).or_else(|| self.limit(rhs, k)),
            _ => None,
        }
    }

    /// Is `e` a whole number the graphics card has, in whatever type it is compared?
    fn is_whole(&mut self, e: &hir::Expr) -> bool {
        let e = bare(self.cx, e);
        match &e.kind {
            H::Local(l, _) if self.wide_var(*l).is_some() => true,
            _ => self.plain_ty(e.ty).is_some_and(Ty::is_int),
        }
    }

    /// Declares `l`, which starts as `init`, when it is a `number` that counts.
    pub(super) fn declare_count(&mut self, l: LocalId, init: &hir::Expr) -> bool {
        if !self.f.counts.get(&l).is_some_and(|c| c.wide) {
            return false;
        }
        let Some(start) = self.start(init) else {
            return false;
        };
        let name = self.f.locals[l.0 as usize].name.clone();
        let v = self.var(&name, Ty::U32, true, None);
        self.emit(StmtKind::Let(v, Some(start)));
        self.f.slots.insert(l, Slot::Var(v));
        true
    }

    /// The variable that the loop with `step` counts with, and what is known of it.
    pub(super) fn counting(&self, step: Option<&hir::Expr>) -> Option<(VarId, Count)> {
        let l = counted(self.cx, step?)?;
        match (self.f.counts.get(&l), self.f.slots.get(&l)) {
            (Some(c), Some(Slot::Var(v))) => Some((*v, *c)),
            _ => None,
        }
    }

    /// The step of a loop that counts with a `number`.
    pub(super) fn count_on(&mut self, v: VarId) -> R<()> {
        let one = Expr::Lit(Lit::U32(1));
        self.emit(StmtKind::Assign(Place::Var(v), Some(BinOp::Add), one));
        Ok(())
    }

    /// What is known of `v` while the body of its loop is checked, and nothing after it.
    pub(super) fn bound(&mut self, v: VarId, most: Option<u32>) {
        self.f.most[v.0] = most;
    }

    /// The variable for `l`, a whole number from 0 of a type no graphics card has: the number of
    /// the run, or what an inner loop counts with.
    pub(super) fn wide_var(&self, l: LocalId) -> Option<VarId> {
        if self.is_wide_run(l) {
            return self.f.split.as_ref().map(|s| s.run);
        }
        let wide = self.f.places.contains_key(&l) || self.f.counts.get(&l).is_some_and(|c| c.wide);
        match self.f.slots.get(&l) {
            Some(Slot::Var(v)) if wide => Some(*v),
            _ => None,
        }
    }

    /// Declares `const at = i * 3 + k`, a `number` made of such variables: a place in an array.
    pub(super) fn declare_place(&mut self, l: LocalId, init: &hir::Expr) -> bool {
        let local = &self.f.locals[l.0 as usize];
        if local.mutable || self.plain_ty(local.ty).is_some() || !self.uses_wide_run(init) {
            return false;
        }
        let name = self.f.locals[l.0 as usize].name.clone();
        let Some(at) = self.wide_index(init) else {
            return false;
        };
        // The place `i * 3` may be cut off where no array is as long.
        let exact = self.most(&at.e).is_some() || self.line(&at.e).is_some_and(|l| l.by == 1);
        let v = self.var(&name, Ty::U32, false, None);
        self.is_line(v, &at.e);
        self.emit(StmtKind::Let(v, Some(at.e)));
        self.f.slots.insert(l, Slot::Var(v));
        self.f.places.insert(l, exact);
        true
    }

    /// Is `l`, a wide variable, the same number as a `u32` whatever is done with it, not only as an
    /// index?
    pub(super) fn is_exact(&self, l: LocalId) -> bool {
        self.f.places.get(&l).copied().unwrap_or(true)
    }

    /// A number that `e`, a whole one, is never above, nor below 0.
    pub(super) fn most(&self, e: &Expr) -> Option<u32> {
        if let Some(n) = self.whole_const(e) {
            return Some(n);
        }
        match e {
            Expr::Var(v) => self.f.most[v.0],
            Expr::Convert(ty, x) if ty.is_int() && self.expr_ty(x).is_int() => {
                self.most(x).filter(|n| *n < 1 << 31)
            }
            Expr::Binary(op, a, b) if self.expr_ty(a).is_int() => match op {
                BinOp::Add => self.most(a)?.checked_add(self.most(b)?),
                BinOp::Mul => self.most(a)?.checked_mul(self.most(b)?),
                BinOp::Rem if self.expr_ty(a) == Ty::U32 => self.whole_const(b)?.checked_sub(1),
                BinOp::BitAnd => self.whole_const(b).or_else(|| self.whole_const(a)),
                _ => None,
            }
            .filter(|n| *n < 1 << 31),
            _ => None,
        }
    }
}

/// Is `e` the length of an array?
fn reads_length(cx: &crate::ctx::Ctx, e: &hir::Expr) -> bool {
    matches!(
        &bare(cx, e).kind,
        H::Call {
            callee: Callee::Intrinsic(Intrinsic::ArrayLen),
            ..
        }
    )
}

/// Is `e` made of variables, numbers and operators alone, so that checking it does nothing else?
pub(super) fn calculates(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Lit(_) | H::Local(..) | H::Global(_) => true,
        H::Cast(x) => calculates(x),
        H::Binary { lhs, rhs, .. } => calculates(lhs) && calculates(rhs),
        _ => false,
    }
}

/// Do the condition or the body of `f` assign `l`? `k < 3 && k++ < 9` is true with a `k` of 3.
fn changes(f: &For<'_>, l: LocalId) -> bool {
    let mut found = false;
    let mut look = |e: &hir::Expr| {
        if let H::Assign { place, .. } | H::CompoundAssign { place, .. } = &e.kind {
            found |= matches!(place.kind, H::Local(x, _) if x == l);
        }
    };
    crate::visit_ref::exprs_in(f.cond, &mut look);
    crate::visit_ref::exprs(f.body, &mut look);
    found
}
