//! The `catch` clauses whose variable is the thrown value itself (`ast::Module::value_catches`).

use velt_common::Span;

use crate::ast::Module;

impl Module {
    /// Does the `catch` binding at `span` get the thrown value itself: as `any` (true) or as
    /// `unknown`?
    pub fn value_catch(&self, span: Span) -> Option<bool> {
        let key = |s: &Span| (s.lo, s.hi);
        let at = (self.value_catches).partition_point(|(s, _)| key(s) < key(&span));
        let (s, any) = self.value_catches.get(at)?;
        (*s == span).then_some(*any)
    }
}
