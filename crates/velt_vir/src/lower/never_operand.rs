//! An operand that never gives a value (a call of type `never`: `-boom()`, `await boom()`,
//! `boom()[0]`, `f(1, boom())`, `` `a${boom()}` ``): the operands before it are evaluated for
//! their effects, then it, and the rest of the expression is dead, so it is never built (#4476).
//! One rule for every position, so that no lowering of an operator, a call or a conversion has
//! to expect a placeholder where its operand's value would be.
//!
//! The question looks through an expression's operands, and their operands, so each expression
//! remembers the answer for its operands while it is lowered (`never_clean`): lowering a chain
//! of `n` operators looks at each operand once, not once per operator above it.

use super::FnLower;
use velt_sema::hir::{self, Callee, ExprKind as E};

/// The key of `e` in `FnLower::never_clean`: its address, which stays its own while the
/// expression that has it as an operand is lowered.
fn key(e: &hir::Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// The operands of `e` that are always evaluated, in evaluation order; `None` for an expression
/// without any. A branch (the right side of `&&`, an arm of `?:` or of a `match`) is not always
/// evaluated, and an assignment's place is written, not read: those positions are left to their
/// own lowering. An intrinsic takes its arguments its own way (a closure to spawn, a marker).
fn operands(e: &hir::Expr) -> Option<Vec<&hir::Expr>> {
    let ops: Vec<&hir::Expr> = match &e.kind {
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
        | E::Field { base: x, .. } => vec![x],
        E::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        E::Logical { lhs, .. } => vec![lhs],
        E::If { cond, .. } => vec![cond],
        E::Match { scrutinee, .. } => vec![scrutinee],
        E::Index { base, index, .. } => vec![base, index],
        E::Call {
            callee: Callee::Intrinsic(_),
            ..
        } => return None,
        E::Call { callee, args } => {
            let callee = match callee {
                Callee::Indirect(c) => Some(&**c),
                _ => None,
            };
            callee.into_iter().chain(args).collect()
        }
        E::AdtLit { fields: xs, .. }
        | E::Variant { args: xs, .. }
        | E::ArrayLit(xs)
        | E::Tuple(xs)
        | E::New { args: xs, .. } => xs.iter().collect(),
        _ => return None,
    };
    Some(ops)
}

impl FnLower<'_, '_> {
    /// Does evaluating `e` never finish: a call of type `never` (lowered with nothing after
    /// it, `finish_call`), a `throw`, or an expression with such an operand? A value of type
    /// `never` that is read (a parameter, a field, a cast) is not: TypeScript lets one hold a
    /// value at run time (`assertNever(x)`).
    pub(super) fn diverges(&mut self, e: &hir::Expr) -> bool {
        if self.never_clean.contains(&key(e)) {
            return false;
        }
        match &e.kind {
            E::Throw(_) => true,
            E::Call { callee, .. } if !matches!(callee, Callee::Intrinsic(_)) => {
                let t = self.sub(e.ty);
                self.cx.is_never(t) || self.diverging_operand(e).is_some()
            }
            E::Block(b) => b.value.as_deref().is_some_and(|v| self.diverges(v)),
            _ => self.diverging_operand(e).is_some(),
        }
    }

    /// The operands of `e` ([`operands`]) up to and including the first that [diverges](Self::diverges).
    fn diverging_operand<'e>(&mut self, e: &'e hir::Expr) -> Option<Vec<&'e hir::Expr>> {
        let mut ops = operands(e)?;
        let at = ops.iter().position(|o| self.diverges(o))?;
        ops.truncate(at + 1);
        Some(ops)
    }

    /// `e` with an operand that never gives a value ([`Self::diverging_operand`]): its operands
    /// up to that one are evaluated as statements (an owned value is dropped at once), and the
    /// position after them is dead. `false` when `e` has no such operand.
    pub(super) fn never_operand(&mut self, e: &hir::Expr) -> bool {
        if self.never_clean.contains(&key(e)) {
            return false;
        }
        let Some(ops) = self.diverging_operand(e) else {
            return false;
        };
        self.end_at(ops);
        true
    }

    /// [`Self::never_operand`] for `expr`, which lowers `e` next when it is `false`: `e`'s
    /// operands are then known not to diverge until [`Self::forget_clean`] (given
    /// `never_clean_added`'s length from before), so that lowering them does not look through
    /// them again.
    pub(super) fn never_operand_or_clean(&mut self, e: &hir::Expr) -> bool {
        let known = self.never_clean.contains(&key(e));
        let Some(mut ops) = operands(e) else {
            return false;
        };
        if !known {
            if let Some(at) = ops.iter().position(|o| self.diverges(o)) {
                ops.truncate(at + 1);
                self.end_at(ops);
                return true;
            }
        }
        for o in ops {
            if self.never_clean.insert(key(o)) {
                self.never_clean_added.push(key(o));
            }
        }
        false
    }

    /// Ends what `never_operand_or_clean` added since `never_clean_added` had length `from`.
    pub(super) fn forget_clean(&mut self, from: usize) {
        for k in self.never_clean_added.drain(from..) {
            self.never_clean.remove(&k);
        }
    }

    /// Evaluates `ops`, the last of which never gives a value, as statements.
    fn end_at(&mut self, ops: Vec<&hir::Expr>) {
        for o in ops {
            self.expr_stmt(o);
        }
        debug_assert!(
            self.dead(),
            "ICE: an operand that never gives a value was evaluated and the position after it is live"
        );
    }
}
