//! A string concatenation's operand: what it is decides its type, and `string` only types an
//! operand that has no type of its own (#4506).
//!
//! `"s" + xs.reduce(f, 0)` converts the number the reduce gives, so the string must not make
//! the reduce's accumulator a `string`; `"k" + JSON.parse(text)` has nothing but the string to
//! infer `T` from. So the operand is checked with no expected type first, and again with
//! `string` only when that check failed (the first one rolled back).
//!
//! An operand inside another one is checked again by each check of the outer one, and trying
//! every level twice per check of the level around it checked the innermost of
//! `"s" + JSON.parse("s" + JSON.parse(...))` 2^depth times (24 levels took minutes). So:
//! - how a nested operand checked is remembered, per operand and the types of the locals it
//!   names (as `trial_memo.rs` does);
//! - inside a first check without an expected type (a trial: rolled back when it fails), an
//!   operand already decided gives its remembered type without being checked again, so a trial
//!   costs what its own level adds;
//! - a trial that succeeded with such placeholders is checked again for real once, by the
//!   outermost operand, where a decided operand is checked once the way it went.
//!
//! Each level is then tried once and checked for real at most twice: linear in the depth.

use velt_syntax::ast;

use super::method_value::strip_parens;
use crate::body::checked_copies::raw_span;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// How an operand of a string concatenation checked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ConcatChoice {
    /// Without an expected type.
    Own,
    /// With `string`, after the check without one failed.
    Hinted,
    /// With errors either way: kept as checked with `string`.
    Failed,
}

/// How [`FnCx::concat_try`] checks an operand.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Try {
    /// Kept, errors and all.
    Keep,
    /// Rolled back if it reports an error.
    Undo,
    /// The first check of an undecided operand: rolled back if it reports an error, and decided
    /// operands inside it give their remembered type unchecked.
    Trial,
}

impl FnCx<'_, '_> {
    /// `e`, an operand of a `+` (or `+=`) whose result is a string: checked without an
    /// expected type, or with `string` when that fails.
    pub(super) fn concat_side(&mut self, e: &ast::Expr, want: Want) -> hir::Expr {
        if let Some(h) = self.shown_cast_null(e, |s, e| s.expr(e, None, Want::Borrow)) {
            return h;
        }
        if !takes_hint(e) {
            return self.expr(e, None, want);
        }
        // Only an operand inside another one is checked again by the outer one's checks.
        let key = (self.concat_depth > 0).then(|| (e.span, self.named_local_types(e)));
        let known = key
            .as_ref()
            .and_then(|k| self.concat_choices.get(k).copied());
        if let (Some(known), true) = (known, self.concat_trials > 0) {
            return self.concat_placeholder(e, known);
        }
        self.concat_depth += 1;
        let (h, choice) = self.concat_checked(e, want, known.map(|k| k.0));
        self.concat_depth -= 1;
        if let Some(k) = key {
            self.concat_choices.insert(k, (choice, h.ty));
        }
        h
    }

    /// A decided operand inside a trial: its remembered type, or (one that failed) an error
    /// the trial counts as one.
    fn concat_placeholder(
        &mut self,
        e: &ast::Expr,
        (choice, ty): (ConcatChoice, TyId),
    ) -> hir::Expr {
        let mut h = self.error_expr(e.span);
        match choice {
            ConcatChoice::Failed => self.concat_marks.failed = true,
            ConcatChoice::Own | ConcatChoice::Hinted => {
                self.concat_marks.placeholders = true;
                h.ty = ty;
            }
        }
        h
    }

    /// `e` checked as `known` says it checked before here, or tried without an expected type
    /// and then with `string`.
    fn concat_checked(
        &mut self,
        e: &ast::Expr,
        want: Want,
        known: Option<ConcatChoice>,
    ) -> (hir::Expr, ConcatChoice) {
        let first = match known {
            None => None,
            Some(ConcatChoice::Failed) => return self.concat_hinted(e, want),
            Some(ConcatChoice::Hinted) => Some(self.cx.ty.str_),
            Some(ConcatChoice::Own) => None,
        };
        // Checked the way it went before, and decided again if that now reports an error.
        if let Some(choice) = known {
            if let (h, true) = self.concat_try(e, first, want, Try::Undo) {
                return (h, choice);
            }
        }
        if let (h, true) = self.concat_try(e, None, want, Try::Trial) {
            return (h, ConcatChoice::Own);
        }
        self.concat_hinted(e, want)
    }

    /// `e` checked with `string`, kept.
    fn concat_hinted(&mut self, e: &ast::Expr, want: Want) -> (hir::Expr, ConcatChoice) {
        let str_ = self.cx.ty.str_;
        match self.concat_try(e, Some(str_), want, Try::Keep) {
            (h, true) => (h, ConcatChoice::Hinted),
            (h, false) => (h, ConcatChoice::Failed),
        }
    }

    /// `e` checked against `exp` as `how` says, and whether that reported no error (a check
    /// rolled back returns a placeholder).
    fn concat_try(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        how: Try,
    ) -> (hir::Expr, bool) {
        let undo = how != Try::Keep;
        let mark = undo.then(|| crate::body::recheck::Mark::here(self.cx));
        let frames = undo.then(|| self.trial_frames());
        let counter = crate::body::recheck::Mark::here(self.cx);
        let diags = self.cx.diags.len();
        let temps = self.call_temps.len();
        let outer = std::mem::take(&mut self.concat_marks);
        let trial = u32::from(how == Try::Trial);
        self.concat_trials += trial;
        let mut h = self.expr(e, exp, want);
        self.concat_trials -= trial;
        // Its own errors, not those of a body it checked on demand (#4945).
        let errors = |s: &Self| counter.own_errors(s.cx);
        let mut ok = !self.concat_marks.failed && !errors(self);
        let rollback = |s: &mut Self, mark: crate::body::recheck::Mark, frames| {
            mark.rollback(s.cx);
            s.cx.diags.truncate(diags);
            s.call_temps.truncate(temps);
            s.restore_trial_frames(frames);
        };
        if let (Some(mark), Some(frames)) = (mark, frames) {
            // A trial outside every other one that holds placeholders is checked for real.
            let redo = ok && self.concat_marks.placeholders && self.concat_trials == 0;
            if !ok || redo {
                rollback(self, mark, frames);
                self.concat_marks = Default::default();
                if !redo {
                    self.concat_marks = outer;
                    return (self.error_expr(e.span), false);
                }
                let mark = crate::body::recheck::Mark::here(self.cx);
                let frames = self.trial_frames();
                h = self.expr(e, exp, want);
                ok = !self.concat_marks.failed && !errors(self);
                if !ok {
                    rollback(self, mark, frames);
                    self.concat_marks = outer;
                    return (self.error_expr(e.span), false);
                }
            }
        }
        self.concat_marks.failed |= outer.failed;
        self.concat_marks.placeholders |= outer.placeholders;
        (h, ok)
    }

    /// `s += e`'s `e`: a narrowed value appended as it is (`as_is_expr`), typed as
    /// `concat_side` says.
    pub(super) fn as_is_concat_side(&mut self, e: &ast::Expr) -> hir::Expr {
        let inner = strip_parens(e);
        let outer = std::mem::replace(&mut self.raw_read, raw_span(inner));
        let mark = self.as_is_spans.len();
        self.mark_value(e, true);
        let h = self.concat_side(e, Want::Borrow);
        self.as_is_spans.truncate(mark);
        self.raw_read = outer;
        h
    }
}

/// Can an expected type change what `e` checks to? Not for a name, a member read, a literal
/// with a type of its own, a template or an operator with a fixed result.
fn takes_hint(e: &ast::Expr) -> bool {
    use ast::ExprKind as K;
    match &strip_parens(e).kind {
        K::Lit(l) => matches!(l, ast::Lit::Null),
        K::Ident(_)
        | K::This
        | K::Super
        | K::Template { .. }
        | K::Member { .. }
        | K::Index { .. }
        | K::Unary { .. }
        | K::Update { .. }
        | K::InstanceOf { .. }
        | K::NumArray(_) => false,
        _ => true,
    }
}

/// What the decided operands inside the check being made gave: placeholders, or an error.
#[derive(Clone, Copy, Default)]
pub(crate) struct ConcatMarks {
    placeholders: bool,
    failed: bool,
}
