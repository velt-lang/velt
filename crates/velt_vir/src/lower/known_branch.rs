//! An `if` whose test this program or this instantiation decides: the branch it takes is lowered as
//! if it were the whole expression, as a place where it is one. A consumer (`expr.rs` `consume`)
//! consumes that branch, and so takes what it moves out of a variable (#6162).

use velt_sema::hir;

use super::FnLower;

mod instance;

impl FnLower<'_, '_> {
    /// The branch of the `if` `e` that is lowered as if it were `e` itself, with no test and no join
    /// temporary, where this program or this instantiation knows which one runs.
    pub(super) fn known_branch<'e>(&mut self, e: &'e hir::Expr) -> Option<&'e hir::Expr> {
        let hir::ExprKind::If { cond, then, els } = &e.kind else {
            return None;
        };
        // The text of a type parameter's value.
        if super::template::is_holds_dynamic(cond) {
            return Some(match self.const_cond(cond) {
                Some(true) => then,
                _ => els,
            });
        }
        // A view chain's test where no view can be (view_options.rs), a test for a rest wrapper
        // where no value is one (closure/rest_unwrap.rs), and one of a field no constructor leaves
        // unset (sema type_tests.rs).
        let never = self.no_view_test(cond)
            || self.no_rest_wrappers(cond, e.ty)
            || self.never_left_unset(cond);
        never.then_some(&**els)
    }
}
