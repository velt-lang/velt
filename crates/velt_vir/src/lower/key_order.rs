//! The order a struct or object type's keys are listed in (`Object.keys`, `for...in`,
//! `console.log`; #1593), merged from the orders the program's literals write
//! (`velt_sema::key_order`, which also orders the fields `JSON.stringify`'s generated writers
//! list).

use velt_sema::hir::{self, DefId};
pub(super) use velt_sema::key_order::KeyOrders;

/// The key orders of the program's types: one walk over every body, once.
pub(super) fn key_orders(hir: &hir::Program) -> KeyOrders {
    velt_sema::key_order::key_orders(&hir.key_orders, |d| match hir.def(d) {
        hir::Def::Adt(a) => a.fields.len(),
        _ => 0,
    })
}

impl super::Cx<'_> {
    /// The field indices of `d` in the order its keys are listed, when that is not their
    /// declaration order (module docs).
    pub(super) fn key_order(&mut self, d: DefId) -> Option<Vec<u32>> {
        let hir = self.hir;
        let orders = self.key_orders.get_or_insert_with(|| key_orders(hir));
        orders.of(d).map(<[u32]>::to_vec)
    }
}
