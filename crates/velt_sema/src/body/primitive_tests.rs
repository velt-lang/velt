//! Conditions that hold only for a primitive, written out: `x === null || (typeof x !== "object" &&
//! typeof x !== "function")`, as a type predicate with that body tells. Where `x` has the type of a
//! type parameter, the branch such a condition guards has no instance for an object type
//! (`FnCx::primitive_guard`): `wrap({ value: x })` in it ends the instances of a `wrap<T>` that
//! calls itself.
//!
//! Both an object and a function must be ruled out: `typeof x !== "object"` alone is true of a
//! function, whose instance runs the branch.

use super::narrow::{is_null, literal_of, typeof_compare};
use super::FnCx;
use crate::hir::LocalId;
use velt_syntax::ast::{BinaryOp, Expr, ExprKind, UnaryOp};

/// What a condition rules out for the variable it is about.
#[derive(Clone, Copy, PartialEq)]
struct Out {
    object: bool,
    function: bool,
}

const BOTH: Out = Out {
    object: true,
    function: true,
};

impl FnCx<'_, '_> {
    /// The variable that holds a primitive wherever `cond` is true (module docs).
    pub(super) fn primitive_where_true(&mut self, cond: &Expr) -> Option<LocalId> {
        let (l, out) = self.ruled_out(cond, true)?;
        (out == BOTH).then_some(l)
    }

    /// What the variable `e` is about can't hold where `e` is `truth`; `None` when that says
    /// nothing of one variable.
    fn ruled_out(&mut self, e: &Expr, truth: bool) -> Option<(LocalId, Out)> {
        let (op, lhs, rhs) = match &e.kind {
            ExprKind::Paren(inner) => return self.ruled_out(inner, truth),
            ExprKind::Unary {
                op: UnaryOp::Not,
                expr,
            } => return self.ruled_out(expr, !truth),
            ExprKind::Binary { op, lhs, rhs } => (*op, lhs, rhs),
            _ => return None,
        };
        match op {
            BinaryOp::And | BinaryOp::Or => {
                let (a, b) = (self.ruled_out(lhs, truth), self.ruled_out(rhs, truth));
                // `a && b` that holds, or `a || b` that doesn't: both sides say so.
                match ((op == BinaryOp::And) == truth, a, b) {
                    (true, Some((l, x)), Some((m, y))) if l == m => {
                        let object = x.object || y.object;
                        let function = x.function || y.function;
                        Some((l, Out { object, function }))
                    }
                    (true, Some(one), None) | (true, None, Some(one)) => Some(one),
                    // One of two sides, and not which: what each of them rules out.
                    (false, Some((l, x)), Some((m, y))) if l == m => {
                        let object = x.object && y.object;
                        let function = x.function && y.function;
                        Some((l, Out { object, function }))
                    }
                    _ => None,
                }
            }
            BinaryOp::Eq | BinaryOp::StrictEq | BinaryOp::NotEq | BinaryOp::StrictNotEq => {
                let equal = matches!(op, BinaryOp::Eq | BinaryOp::StrictEq);
                let strict = matches!(op, BinaryOp::StrictEq | BinaryOp::StrictNotEq);
                self.ruled_out_equal(lhs, rhs, strict, equal == truth)
            }
            _ => None,
        }
    }

    /// [`Self::ruled_out`] of `lhs === rhs` (`==` when not `strict`), or with `equal` false of its
    /// opposite.
    fn ruled_out_equal(
        &mut self,
        lhs: &Expr,
        rhs: &Expr,
        strict: bool,
        equal: bool,
    ) -> Option<(LocalId, Out)> {
        if let Some((operand, tag)) = typeof_compare(lhs, rhs) {
            let out = Out {
                object: (tag == "object") != equal,
                function: (tag == "function") != equal,
            };
            return Some((self.named_local(operand)?, out));
        }
        // `x === null`, `x === "a"`: that value (`x == "a"` holds for an `["a"]` in JavaScript).
        let fixed = |e: &Expr| is_null(e) || strict && literal_of(e).is_some();
        let x = match (fixed(lhs), fixed(rhs)) {
            (false, true) => lhs,
            (true, false) => rhs,
            _ => return None,
        };
        let l = self.named_local(x)?;
        equal.then_some((l, BOTH))
    }
}
