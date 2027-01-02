//! An element that an array pattern names and that may be missing:
//!
//! ```ts ignore
//! const [cmd, arg] = line.split(" ");
//! if (!arg) { … }      // arg ?? d, arg === undefined, typeof arg, arg?.length
//! ```
//!
//! Where the function asks whether `arg` is there, `arg` is the `undefined` that JavaScript gives past
//! the end, as the element itself is where it is asked for (`expr/past_end.rs`): a checked copy of a
//! place that may have been cleared (`checked_copies`), so a use that needs the value stops the program
//! when it isn't there. A name that nothing asks for is read as before, and a shorter array stops the
//! program where it is taken apart.
//!
//! Only for a list that the declaration makes (`makes_list`). The elements of one that exists are read where
//! they are, and one that may be missing would be a copy with a test: a loop over pairs that are all there
//! would pay for it (#8681).
//!
//! The constants of a module: `crate::missing_constants`.

use velt_syntax::ast::{self, PatternKind as P};

use super::FnCx;
use crate::asked_names::{makes_list, Asked};

impl FnCx<'_, '_> {
    /// Does `p`, which takes `e` apart, name an element that the function asks for and that `e`, a list made
    /// there, may not have?
    pub(super) fn names_missing_element(&mut self, p: &ast::Pattern, e: &ast::Expr) -> bool {
        let P::Array { elems, .. } = &p.kind else {
            return false;
        };
        makes_list(e)
            && elems.iter().any(|e| match &e.kind {
                P::Ident(i) => self.asks_for_name(&i.name),
                _ => false,
            })
    }

    /// Does this function, or a closure in it, ask whether a variable `name` is there?
    pub(super) fn asks_for_name(&mut self, name: &str) -> bool {
        if self.cx.scopes[self.module].is_std || self.loses_facts(name) {
            return false;
        }
        // Once for a function and the closures in it.
        let known = |f: &super::frame::Frame| f.asked_names.as_ref().map(|n| n.contains(name));
        if let Some(asked) = known(self.outer.first().unwrap_or(&self.f)) {
            return asked;
        }
        let mut asked = Asked::default();
        self.walk_body(&mut asked);
        let asks = asked.names.contains(name);
        self.outer.first_mut().unwrap_or(&mut self.f).asked_names = Some(asked.names);
        asks
    }
}
