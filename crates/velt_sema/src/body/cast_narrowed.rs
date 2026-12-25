//! Variables, fields and module variables that are not null only because a cast was assigned to
//! them (`this.v = x as string`, #5301), and that a call may set to `null` again.

use super::narrow::Fact;
use super::FnCx;
use crate::hir::{LocalId, Nothing};
use velt_common::Span;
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

    /// Is `l`, read at `span`, taken as it is because it is a value of an inferred result
    /// (`Frame::result_spans`)? A path that only a write through a temporary narrowed
    /// (`Frame::written_paths`), if something ran since that may have cleared it, and a copy of
    /// one: before such writes narrowed a path, a function without a written result type gave what
    /// was there. Not where a test since then ruled `null` out.
    pub(crate) fn given_as_is(&self, l: LocalId, span: Span) -> bool {
        self.f.result_spans.contains(&span)
            && self.is_narrowed(l)
            && !self.is_narrowed(tested(l))
            && (self.is_written_copy(l) || self.changed_since_write(l))
    }

    /// Mark the reads that give `e`'s value as values of an inferred result. The caller truncates
    /// `result_spans`.
    pub(crate) fn mark_result(&mut self, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::Paren(x) => self.mark_result(x),
            ast::ExprKind::Cond { then, els, .. } => {
                self.mark_result(then);
                self.mark_result(els);
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                lhs,
                rhs,
            } => {
                self.mark_result(lhs);
                self.mark_result(rhs);
            }
            ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } => {
                self.f.result_spans.push(e.span);
            }
            _ => {}
        }
    }

    /// Is `e` a path of [`Self::given_as_is`] that something may have cleared since the write, or
    /// a copy of one; or does a branch of it name such a path?
    pub(crate) fn written_source(&mut self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Paren(x) => self.written_source(x),
            ast::ExprKind::Cond { then, els, .. } => {
                self.names_written(then) || self.names_written(els)
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                lhs,
                rhs,
            } => self.names_written(lhs) || self.names_written(rhs),
            _ => {
                self.names_written(e)
                    && match self.existing_field_token(e) {
                        Some(t) => self.cast_narrowed(t) && self.changed_since_write(t),
                        None => true,
                    }
            }
        }
    }

    /// Is `e` a path that only a write through a temporary narrowed, or a copy of one?
    fn names_written(&mut self, e: &ast::Expr) -> bool {
        if let Some(l) = self.named_local(e) {
            return self.is_written_copy(l);
        }
        let token = self.existing_field_token(e);
        token.is_some_and(|t| self.f.written_paths.contains_key(&t) && self.cast_narrowed(t))
    }

    /// Is it a copy of a path that a write narrowed (`Frame::written_paths`)?
    pub(crate) fn is_written_copy(&self, l: LocalId) -> bool {
        self.captured_from(l, |f, l| {
            f.checked_copies.contains(&l) && f.written_paths.contains_key(&l)
        })
    }

    /// Checked copy `local` was declared as what `source` holds: it is not null, if `source` is a
    /// path that a write narrowed and that may have been cleared since only where that is needed.
    pub(crate) fn narrow_copy(&mut self, local: LocalId, source: &ast::Expr) {
        if !self.names_written(source) {
            return self.narrow(&Fact::NonNull(local));
        }
        let from = (self.named_local(source)).or_else(|| self.existing_field_token(source));
        let solid = from.is_some_and(|l| self.is_narrowed(tested(l)));
        match solid || !self.written_source(source) {
            true => self.narrow(&Fact::NonNull(local)),
            false => self.narrow(&Fact::Excludes(local, Nothing::Both)),
        }
        let now = self.effects_now();
        self.f.written_paths.insert(local, now);
    }

    /// May a call set `l` to `null` after a test of it: is it the token of a field path or of a
    /// module variable, or a variable a closure assigns?
    pub(crate) fn may_be_cleared(&self, l: LocalId) -> bool {
        self.token_path(l).is_some()
            || self.f.global_tokens.iter().any(|t| t.token == l)
            || self.closure_assignment(l).is_some()
    }
}
