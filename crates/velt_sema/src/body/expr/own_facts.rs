//! The questions of [`super::proxy_field_errors`]' program facts that the walk over the program's own
//! source for all of them answers (`crate::source_facts`).

use velt_syntax::ast;
use velt_syntax::visit::{walk_module, Both, Visit};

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

    /// Those of module `m` alone, and what a second walk finds where a getter throws in the program
    /// (`FnCx::find_json_code`): the program's are those of its modules, all together.
    pub(crate) fn of_module(m: &ast::Module) -> (u16, u16) {
        let mut found = Finds::default();
        let mut reads = json_errors::OwnCode::with_reads();
        walk_module(m, &mut found);
        walk_module(m, &mut reads);
        (found.bits(), reads.found)
    }

    /// Does the second walk count for a program with the bits `first`?
    pub(crate) fn read_too(first: u16) -> bool {
        first & super::proxy_field_errors::GETTER_THROWS != 0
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
