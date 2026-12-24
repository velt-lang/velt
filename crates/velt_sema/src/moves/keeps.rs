//! What the operands of a call keep borrowed until the call returns, the left side of an operator
//! until the right one is evaluated, and an index expression's array until the index is.
//!
//! `g(xs, xs)` with an owned first param and a borrowed second one hands the callee the array
//! twice: the callee may free the first while it still reads the second (#5467). Each operand is
//! checked where it is evaluated, before the call moves any, so the borrow alone never looked
//! like a use after the move. Once every operand is evaluated and the moves are made,
//! [`Moves::kept_borrows`] looks at the borrows again: a soft move that one of them overlaps
//! becomes a share, any other is a use of a moved value.
//!
//! Only an operand that hands on the borrow itself counts. Lowering shares a borrowed place where
//! a value of its own is made of it (an optional, a conditional, an element of an array).

use velt_common::Span;

use super::expr::{outer_mode, place_path};
use super::state::{Flow, MoveKind, Path};
use super::Moves;
use crate::hir::{Callee, DefId, Expr, ExprKind, Intrinsic, LocalId, PassMode, UseMode};

/// A borrow that lasts for the whole call.
pub(super) struct Kept {
    pub(super) local: LocalId,
    pub(super) path: Path,
    pub(super) span: Span,
}

/// The place `e` borrows, up to its first index or read of a `shared` value: which element an
/// index means is not known here, so a borrowed element holds the array, and what a `shared`
/// value holds lives as long as its handle.
pub(super) fn borrowed_root(e: &Expr) -> Option<Kept> {
    if let Some((local, path)) = place_path(e) {
        let span = e.span;
        return Some(Kept { local, path, span });
    }
    match &e.kind {
        ExprKind::Index { base, .. }
        | ExprKind::Field { base, .. }
        | ExprKind::UnwrapSome(base, _)
        | ExprKind::UnwrapVariant { expr: base, .. }
        | ExprKind::Downcast(base) => borrowed_root(base),
        ExprKind::Call {
            callee: Callee::Intrinsic(Intrinsic::SharedRead),
            args,
        } => args.first().and_then(borrowed_root),
        _ => None,
    }
}

impl Moves<'_> {
    /// Checks what the operands `xs` keep borrowed against the moves of the same call (or, for the
    /// left side of an operator, of the right one). `moved` are the moves made by the call itself:
    /// the operand's index and its span.
    pub(super) fn kept_borrows(&mut self, xs: &[Expr], moved: &[(usize, Span)], st: &mut Flow) {
        // Nothing is moved (most calls): no borrow can overlap a move.
        if !st.as_ref().is_some_and(|s| s.any_moved()) {
            return;
        }
        let mut kept = vec![];
        for (i, x) in xs.iter().enumerate() {
            self.keeps(x, &mut kept);
            for k in kept.drain(..) {
                self.kept_borrow(&k, i, moved, st);
            }
        }
    }

    /// Checks `base`, the array of an index expression, against the moves its index made
    /// (`xs[f(xs)]`).
    pub(super) fn kept_base(&mut self, base: &Expr, st: &mut Flow) {
        if let Some(k) = borrowed_root(base) {
            self.kept_borrow(&k, 0, &[], st);
        }
    }

    /// `k`, a borrow of operand `at`.
    fn kept_borrow(&mut self, k: &Kept, at: usize, moved: &[(usize, Span)], st: &mut Flow) {
        let Some(s) = st else { return };
        let i = k.local.0 as usize;
        if !s.overlaps(i, &k.path) {
            return;
        }
        // A move of a later operand that cannot become a share is reported as a move of what the
        // call has borrowed (`crate::ownership::exclusive`).
        let earlier = |span: Span| (moved.iter()).any(|(j, m)| *m == span && *j < at);
        let mut hard = s.moved_at(i).iter().filter(|m| m.1 != MoveKind::Soft);
        if hard.any(|(span, _)| !earlier(*span)) {
            return;
        }
        self.use_path(k.local, &k.path, UseMode::Borrow, k.span, st, false);
    }

    /// The borrows the value of `e` holds.
    fn keeps(&self, e: &Expr, out: &mut Vec<Kept>) {
        match &e.kind {
            ExprKind::Local(..)
            | ExprKind::Field { .. }
            | ExprKind::UnwrapSome(..)
            | ExprKind::UnwrapVariant { .. }
            | ExprKind::Downcast(_) => {
                if matches!(outer_mode(e), UseMode::Borrow | UseMode::BorrowMut) {
                    out.extend(borrowed_root(e));
                }
            }
            ExprKind::Call {
                callee: Callee::Intrinsic(Intrinsic::SharedRead),
                ..
            } => out.extend(borrowed_root(e)),
            ExprKind::Closure(d) => self.closure_keeps(*d, e.span, out),
            ExprKind::Upcast(x) => self.keeps(x, out),
            // A borrowed value passed as a union: the member is the place itself.
            ExprKind::Variant { args, .. } => args.iter().for_each(|x| self.keeps(x, out)),
            _ => {}
        }
    }

    /// The variables closure `d` borrows. None of them holds a closure that borrows in turn: a
    /// closure another one captures escapes (`crate::ownership::local_closures`).
    fn closure_keeps(&self, d: DefId, span: Span, out: &mut Vec<Kept>) {
        let caps = self.captures.get(&d).into_iter().flatten();
        let borrows = caps.filter(|c| matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut));
        out.extend(borrows.map(|c| Kept {
            local: c.outer,
            path: vec![],
            span,
        }));
    }
}
