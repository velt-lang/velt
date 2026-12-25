//! Variables, fields and module variables that are not null only because a cast was assigned to
//! them (`this.v = x as string`, #5301), and that a call may set to `null` again.

use super::FnCx;
use crate::hir::LocalId;
use velt_syntax::ast;

/// The mark in a scope's `narrowed` that `l`, which is there too, was tested (or assigned a value
/// that shows it is not null), not only assigned a cast (`FnCx::cast_narrowed`): no local's id.
pub(crate) fn tested(l: LocalId) -> LocalId {
    LocalId(u32::MAX - l.0)
}

impl FnCx<'_, '_> {
    /// Is `l`, which a call may set to `null` again (`may_be_cleared`), not null only because a
    /// cast was assigned to it (`this.v = x as string`)? Its reads take the payload where only
    /// that will do (`this.v.length`), and the value as it is anywhere else (`String(this.v)`,
    /// `{ v: this.v }`), which prints `null` after such a call, as in JavaScript. So are those of
    /// a moved element (`moved_elements`) and of a path tested through `x!`.
    pub(crate) fn cast_narrowed(&self, l: LocalId) -> bool {
        let cast = self.is_narrowed(l) && !self.is_narrowed(tested(l)) && self.may_be_cleared(l);
        cast || self.element_moved(l) || self.f.asserted_paths.contains(&l)
    }

    /// Is `e`, or a branch of it (`c ? e : x`, `e || x`), a path that only a write through a
    /// temporary narrowed (`Frame::written_paths`)? Before such a write narrowed it, a function
    /// without a written result type gave the value as it is.
    pub(crate) fn written_source(&mut self, e: &ast::Expr) -> bool {
        if self.f.written_paths.is_empty() {
            return false;
        }
        match &e.kind {
            ast::ExprKind::Paren(x) => self.written_source(x),
            ast::ExprKind::Cond { then, els, .. } => {
                self.written_source(then) || self.written_source(els)
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                lhs,
                rhs,
            } => self.written_source(lhs) || self.written_source(rhs),
            _ => (self.existing_field_token(e))
                .is_some_and(|t| self.f.written_paths.contains(&t) && self.cast_narrowed(t)),
        }
    }

    /// May a call set `l` to `null` after a test of it: is it the token of a field path or of a
    /// module variable, or a variable a closure assigns?
    pub(crate) fn may_be_cleared(&self, l: LocalId) -> bool {
        self.token_path(l).is_some()
            || self.f.global_tokens.iter().any(|t| t.token == l)
            || self.closure_assignment(l).is_some()
    }
}
