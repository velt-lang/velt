//! Conditions that hold only for a primitive, written out: `x === null || (typeof x !== "object" &&
//! typeof x !== "function")`, as a type predicate with that body tells. Where `x` has the type of a
//! type parameter and the branch calls its own function with a type made of the parameter
//! (`wrap({ value: x })` in `wrap<T>`), the branch has no instance for an object type, as under a
//! predicate (`FnCx::primitive_guard`): the instances of `wrap` end there.
//!
//! Only there: a value typed as an object may hold `null` all the same (`foo: Foo = null as any`),
//! which a condition like `x === null` is there to find, and an instance without the branch stops
//! where it holds.
//!
//! Both an object and a function must be ruled out: `typeof x !== "object"` alone is true of a
//! function, whose instance runs the branch.

use super::narrow::{is_null, literal_of, typeof_compare};
use super::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, Callee, DefId, ExprKind as H, LocalId, TyKind};
use velt_syntax::ast::{BinaryOp, Expr, ExprKind, UnaryOp};

/// What a condition rules out for the variable it is about.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Out {
    object: bool,
    function: bool,
}

const BOTH: Out = Out {
    object: true,
    function: true,
};

impl FnCx<'_, '_> {
    /// The condition `c` of an `if` (`cond` in the source) with its branch checked: guarded where
    /// it holds only for a primitive and the branch makes instances without end (module docs).
    pub(super) fn tested_guard(
        &mut self,
        cond: &Expr,
        c: hir::Expr,
        branch: &hir::Block,
    ) -> hir::Expr {
        let Some((l, BOTH)) = self.ruled_out(cond, true) else {
            return c;
        };
        let Some(&own) = self.cx.checking.last() else {
            return c;
        };
        let (cx, mut grows) = (&*self.cx, false);
        crate::visit_ref::exprs(branch, &mut |e| grows |= calls_itself_grown(cx, own, e));
        match grows {
            true => self.guarded(l, c),
            false => c,
        }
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

/// Is `e` a call in the body of `own` of that function, with a type argument made of its type
/// parameters (`{ value: T }`, `T[]`; not `T` or `T | undefined`)?
fn calls_itself_grown(cx: &Ctx, own: DefId, e: &hir::Expr) -> bool {
    let H::Call {
        callee: Callee::Def(d, targs),
        ..
    } = &e.kind
    else {
        return false;
    };
    let grown = |&t: &hir::TyId| {
        let core = cx.ty.core(t).unwrap_or(t);
        cx.ty.mentions_param(core) && !matches!(cx.ty.kind(core), TyKind::Param(_))
    };
    targs.iter().any(grown) && same_function(cx, *d, own)
}

/// Are `a` and `b` one function, or signatures of one overloaded function (`signal#1`)?
fn same_function(cx: &Ctx, a: DefId, b: DefId) -> bool {
    let (Some(f), Some(g)) = (cx.try_fn(a), cx.try_fn(b)) else {
        return false;
    };
    let written = |name: &str| name.split('#').next().unwrap_or(name).to_string();
    a == b || f.module == g.module && written(&f.name) == written(&g.name)
}
