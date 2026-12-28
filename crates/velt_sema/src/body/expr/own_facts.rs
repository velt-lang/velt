//! The questions of [`super::proxy_field_errors`]' program facts that the walk over the program's own
//! source for all of them answers (`crate::source_facts`).

use velt_syntax::ast;
use velt_syntax::visit::{Both, Visit};

use super::{getter_only, json_errors, literal_receiver};

/// Looks for each.
#[derive(Default)]
pub(crate) struct Finds(
    Both<getter_only::Find, Both<json_errors::OwnCode, literal_receiver::Find>>,
);

impl Finds {
    /// The bits of `FnCx::program_facts` found.
    pub(crate) fn bits(&self) -> u16 {
        let Both(getters, Both(json, receivers)) = &self.0;
        getters.bits() | json.found | receivers.bits()
    }
}

impl<'a> Visit<'a> for Finds {
    fn item(&mut self, item: &'a ast::Item) {
        self.0.item(item);
    }
    fn expr(&mut self, e: &'a ast::Expr) {
        self.0.expr(e);
    }
}
