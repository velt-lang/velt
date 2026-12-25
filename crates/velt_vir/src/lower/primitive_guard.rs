//! `if (g(x) && MayHoldPrimitive(x))` (hir_encodings.md "Type predicates on a type parameter") in an
//! instance where `x` is an object: `g(x)` runs, its branch is not lowered, and the program stops
//! where `g(x)` holds all the same.

use velt_sema::hir::{self, TyId};

use super::FnLower;

impl FnLower<'_, '_> {
    /// The test `g(x)` of a condition `g(x) && MayHoldPrimitive(x)` whose `MayHoldPrimitive`
    /// is `false` in this instantiation (sema `primitive_guard`), and the type of `x`.
    pub(super) fn ruled_out_guard<'e>(
        &mut self,
        cond: &'e hir::Expr,
    ) -> Option<(&'e hir::Expr, TyId)> {
        let hir::ExprKind::Logical {
            op: hir::LogicOp::And,
            lhs,
            rhs,
        } = &cond.kind
        else {
            return None;
        };
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::MayHoldPrimitive),
            args,
        } = &rhs.kind
        else {
            return None;
        };
        let t = self.sub(args.first()?.ty);
        (self.const_cond(rhs) == Some(false)).then_some((&**lhs, t))
    }

    /// What the program stops with where the test `test` ruled out for a value of type `t` holds:
    /// the predicate it calls was wrong, or a value typed as an object holds none.
    pub(super) fn ruled_out_message(&mut self, test: &hir::Expr, t: TyId) -> String {
        if let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, _),
            ..
        } = &test.kind
        {
            if let hir::Def::Fn(f) = self.cx.hir.def(*d) {
                let name = f.name.rsplit("::").next().unwrap_or("");
                return format!(
                    "TypeError: the type predicate `{name}` returned true for an object, which its type rules out"
                );
            }
        }
        let name = self.cx.type_name(t);
        format!(
            "TypeError: `null`, `undefined` or a primitive in a value of type `{name}`, which holds objects"
        )
    }
}
