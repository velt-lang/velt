//! Variables, fields and module variables that are not null only because a cast was assigned to
//! them (`this.v = x as string`, #5301), and that a call may set to `null` again.

use super::FnCx;
use crate::hir::LocalId;

/// The mark in a scope's `narrowed` that `l`, which is there too, was tested (or assigned a value
/// that shows it is not null), not only assigned a cast (`FnCx::cast_narrowed`): no local's id.
pub(crate) fn tested(l: LocalId) -> LocalId {
    LocalId(u32::MAX - l.0)
}

impl FnCx<'_, '_> {
    /// Is `l`, which a call may set to `null` again (`may_be_cleared`), not null only because a
    /// cast was assigned to it (`this.v = x as string`)? Its reads take the payload where only
    /// that will do (`this.v.length`), and the value as it is anywhere else (`String(this.v)`,
    /// `{ v: this.v }`), which prints `null` after such a call, as in JavaScript.
    pub(crate) fn cast_narrowed(&self, l: LocalId) -> bool {
        let cast = self.is_narrowed(l) && !self.is_narrowed(tested(l)) && self.may_be_cleared(l);
        cast || self.element_moved(l)
    }

    /// Is `l` the token of an array's element, tested before its array put another one there
    /// (`FnCx::elements_moved`)? It is read like one a cast was assigned to.
    pub(crate) fn element_moved(&self, l: LocalId) -> bool {
        self.f.moved_elements.contains(&l)
    }

    /// May a call set `l` to `null` after a test of it: is it the token of a field path or of a
    /// module variable, or a variable a closure assigns?
    pub(crate) fn may_be_cleared(&self, l: LocalId) -> bool {
        self.token_path(l).is_some()
            || self.f.global_tokens.iter().any(|t| t.token == l)
            || self.closure_assignment(l).is_some()
    }
}
