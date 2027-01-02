//! `a == b` of two values of a union of primitives of more than one kind (`number | string`), as JavaScript
//! compares them: `a === b`, or the same number where their kinds differ (`1 == "1"`, `true == "1"`). It is
//! checked as that, written out, so nothing of it goes through an `any`. Only one that may hold a `bigint`
//! does: that converts a text to a bigint, and compares it with a number exactly.
//!
//! Not a comparison that narrows an operand to some of its members, as one with a literal does (`v == 1`,
//! `loose_literals`): there `v` is a number. That an operand is no nothing holds after a conversion too.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp};

use crate::body::narrow::Fact;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, TyId, UseMode};
use crate::read_first::may_run_code;

/// The kinds a number comes of, by their `typeof`, and the one that no number holds exactly.
const KINDS: [&str; 4] = ["number", "string", "boolean", BIGINT];
const BIGINT: &str = "bigint";

impl FnCx<'_, '_> {
    /// `l == r` (`negate`: `!=`) of the operands `of` (module docs), and of a type that may hold `null` and
    /// `undefined` ([`Self::loose_three_state_eq`]). `Err` gives the operands back otherwise.
    pub(in crate::body::expr) fn loose_eq(
        &mut self,
        of: (&ast::Expr, &ast::Expr),
        l: hir::Expr,
        r: hir::Expr,
        negate: bool,
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        let kinds = match l.ty == r.ty {
            true => self.number_kinds(l.ty),
            false => vec![],
        };
        if let (2.., Some(number)) = (kinds.len(), self.cx.prelude_fn("Number")) {
            let (when_equal, when_not) = self.eq_facts(of.0, of.1, false);
            let whole = when_equal.iter().all(|f| matches!(f, Fact::NonNull(_)));
            let whole = whole && when_not.is_empty();
            if let (true, true, Some(any)) = (whole, kinds.contains(&BIGINT), self.any_ty()) {
                // Of primitives, so unlike a comparison of two `any`s it throws nothing.
                let of = vec![self.dynamic_operand(l, any), self.dynamic_operand(r, any)];
                // The hook calls the bigint's methods.
                self.note_dyn_members();
                let bool_ = self.cx.ty.bool_;
                let equal = self.intrinsic(Intrinsic::AnyLooseEq, of, bool_, span);
                return Ok(self.negated(equal, negate, span));
            }
            if whole {
                let nothing = self.cx.ty.core(l.ty).is_some();
                // What the right side runs may assign the left one's variable.
                let held = may_run_code(of.1);
                let mut lets = vec![];
                let l = self.compared(l, held, &mut lets);
                let r = self.compared(r, false, &mut lets);
                let equal = self.equal_loosely((l, r), (&kinds, nothing), number, span);
                let equal = self.with_lets(lets, equal);
                return Ok(self.negated(equal, negate, span));
            }
        }
        self.loose_three_state_eq(l, r, negate, span)
    }

    /// The [`KINDS`] of the members of union `t` (also one with a nothing).
    fn number_kinds(&mut self, t: TyId) -> Vec<&'static str> {
        let t = self.cx.ty.core(t).unwrap_or(t);
        if self.param_shaped(t) {
            return vec![];
        }
        let members = self.cx.union_members(t).unwrap_or_default();
        let tags: Vec<&str> = members.iter().map(|m| self.cx.typeof_tag(*m)).collect();
        KINDS.into_iter().filter(|k| tags.contains(k)).collect()
    }

    /// [`Self::loose_eq`] of two variables.
    fn equal_loosely(
        &mut self,
        (a, b): (hir::Expr, hir::Expr),
        (kinds, nothing): (&[&'static str], bool),
        number: DefId,
        span: Span,
    ) -> hir::Expr {
        let bool_ = self.cx.ty.bool_;
        let same = match self.loose_three_state_eq(a.clone(), b.clone(), false, span) {
            Ok(h) => h,
            Err(ab) => self.binary_checked(BinaryOp::Eq, ab.0, ab.1, span),
        };
        // Of two kinds and no nothing, one test tells them apart.
        let tests = match nothing {
            true => kinds,
            false => &kinds[1..],
        };
        let mut apart: Option<hir::Expr> = None;
        for kind in tests {
            let is = |cx: &Ctx, t: TyId| cx.typeof_tag(t) == *kind;
            let [lhs, rhs] = [&a, &b].map(|v| self.holds(v, &is, span));
            let (lhs, rhs) = (Box::new(lhs), Box::new(rhs));
            let op = hir::BinOp::NotEq;
            let differ = self.mk(H::Binary { op, lhs, rhs }, bool_, span);
            apart = Some(match apart {
                None => differ,
                Some(x) => self.logic_of(hir::LogicOp::Or, x, differ, span),
            });
        }
        let mut test = apart.expect("ICE: a union of two kinds");
        if nothing {
            for v in [&a, &b] {
                let held = self.holds(v, &|_, _| true, span);
                test = self.logic_of(hir::LogicOp::And, test, held, span);
            }
        }
        let [lhs, rhs] = [a, b].map(|v| Box::new(self.number_of(number, v, span)));
        let op = hir::BinOp::Eq;
        let numbers = self.mk(H::Binary { op, lhs, rhs }, bool_, span);
        let converted = self.logic_of(hir::LogicOp::And, test, numbers, span);
        self.logic_of(hir::LogicOp::Or, same, converted, span)
    }

    /// Does `v` hold a value of a member `is` takes?
    fn holds(&mut self, v: &hir::Expr, is: &dyn Fn(&Ctx, TyId) -> bool, span: Span) -> hir::Expr {
        self.type_test(v.clone(), is, &|_| false, span).expr
    }

    fn logic_of(
        &mut self,
        op: hir::LogicOp,
        lhs: hir::Expr,
        rhs: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let bool_ = self.cx.ty.bool_;
        let (lhs, rhs) = (Box::new(lhs), Box::new(rhs));
        self.mk(H::Logical { op, lhs, rhs }, bool_, span)
    }

    /// `h` as a read of a variable, which can be made more than once: its own, or one declared in `lets`
    /// (`held`: always).
    fn compared(&mut self, h: hir::Expr, held: bool, lets: &mut Vec<hir::Stmt>) -> hir::Expr {
        let (ty, span) = (h.ty, h.span);
        let local = match h.kind {
            H::Local(l, _) if !held => l,
            _ => {
                let h = self.share_if_place(h);
                self.let_temp("<compared>", h, false, lets)
            }
        };
        self.mk(H::Local(local, UseMode::Borrow), ty, span)
    }
}
