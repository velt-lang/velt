//! The read-only traversal of HIR bodies ([`crate::visit_ref`]) for this pass and `local_async`,
//! and a step of it for walks that choose their way.

use crate::hir::{Callee, Expr, ExprKind as E};
pub(crate) use crate::visit_ref::{block, expr, stmt, Visit};

/// The direct sub-expressions of `e` (a block's statements are left to the caller).
pub(in crate::ownership) fn children(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    match &e.kind {
        E::Lit(_)
        | E::ConstArray(_)
        | E::Global(_)
        | E::FnRef(..)
        | E::Closure(_)
        | E::Local(..) => {}
        E::Unary { expr: x, .. }
        | E::Cast(x)
        | E::Await(x)
        | E::WrapSome(x)
        | E::UnwrapSome(x, _)
        | E::UnwrapVariant { expr: x, .. }
        | E::Upcast(x)
        | E::Downcast(x)
        | E::ToDyn { expr: x, .. }
        | E::Throw(x)
        | E::Field { base: x, .. } => f(x),
        E::Binary { lhs, rhs, .. } | E::Logical { lhs, rhs, .. } => {
            f(lhs);
            f(rhs);
        }
        E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
            f(place);
            f(value);
        }
        E::Index { base, index, .. } => {
            f(base);
            f(index);
        }
        E::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                f(c);
            }
            args.iter().for_each(&mut *f);
        }
        E::If { cond, then, els } => {
            f(cond);
            f(then);
            f(els);
        }
        E::AdtLit { fields: xs, .. }
        | E::Variant { args: xs, .. }
        | E::ArrayLit(xs)
        | E::Tuple(xs)
        | E::New { args: xs, .. } => xs.iter().for_each(&mut *f),
        E::Block(_) => {}
        E::Match { scrutinee, arms } => {
            f(scrutinee);
            for a in arms {
                if let Some(g) = &a.guard {
                    f(g);
                }
                f(&a.body);
            }
        }
    }
}
