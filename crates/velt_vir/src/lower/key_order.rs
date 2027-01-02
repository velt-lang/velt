//! The order a struct or object type's keys are listed in (`Object.keys`, `for...in`,
//! `console.log`; #1593), merged from the orders the program's literals write
//! (`velt_sema::key_order`, which also orders the fields `JSON.stringify`'s generated writers
//! list).

use super::whole::Whole;
use crate::lower::record::{Overview, Said};
use velt_sema::hir::{self, DefId};
pub(super) use velt_sema::key_order::KeyOrders;

/// The key orders of the program's types: one walk over every body, once.
pub(super) fn key_orders(hir: Whole<'_>, o: Overview<'_>) -> KeyOrders {
    let adt = |d: DefId| match hir.def(d) {
        hir::Def::Adt(a) => Some(a),
        _ => None,
    };
    velt_sema::key_order::key_orders_with(
        hir.key_orders().all(o),
        |d| adt(d).map_or(0, |a| a.fields.len()),
        |d| adt(d).is_some_and(velt_sema::key_order::may_carry_order),
        &velt_sema::key_order::ordered_classes(hir.program(o)),
    )
}

impl super::Cx<'_> {
    /// The field indices of `d` in the order its keys are listed, when that is not their
    /// declaration order (module docs).
    pub(super) fn key_order(&mut self, d: DefId) -> Option<Vec<u32>> {
        crate::lower::record::answer("key_order", d, |o| self.find_key_order(d, o))
    }

    fn find_key_order(&mut self, d: DefId, o: Overview<'_>) -> Option<Vec<u32>> {
        let hir = self.hir;
        let orders = self.key_orders.get_or_insert_with(|| key_orders(hir, o));
        orders.of(d).map(<[u32]>::to_vec)
    }

    /// The order the literal at `at` writes its keys in, when that is not the declaration's
    /// (`hir::Program::literal_orders`).
    pub(super) fn literal_order(&self, at: velt_common::Span) -> Option<Vec<u32>> {
        self.literal_entry(at)
            .filter(|o| o.first() != Some(&velt_sema::key_order::SPREAD_PLAN))
    }

    /// The plan of the spread literal at `at` (`key_order::SPREAD_PLAN`), after its marker.
    pub(super) fn spread_plan(&self, at: velt_common::Span) -> Option<Vec<u32>> {
        let o = self.literal_entry(at)?;
        (o.first() == Some(&velt_sema::key_order::SPREAD_PLAN)).then(|| o[1..].to_vec())
    }

    /// The entry of `hir::Program::literal_orders` for the literal at `at`.
    pub(in crate::lower) fn literal_entry(&self, at: velt_common::Span) -> Option<Vec<u32>> {
        let find = |o: Overview<'_>| {
            let l = self.hir.literal_orders().all(o);
            let key = |s: &velt_common::Span| (s.file.0, s.lo, s.hi);
            let i = l.binary_search_by_key(&key(&at), |(s, _)| key(s)).ok()?;
            Some(l[i].1.clone())
        };
        super::record::answer_as("literal_order", at, find, say_order)
    }

    /// Is the function being built generated code (a module a source generator wrote)? Its
    /// writes of optional fields keep an object's key order: std's `JSON.parse` builds an object
    /// with a literal in declaration order and assigns the optional fields the text has.
    pub(super) fn in_generated_code(&self) -> bool {
        self.cur_def.is_some_and(|d| self.generated_code(d))
    }

    /// Is function `d` generated code?
    pub(super) fn generated_code(&self, d: DefId) -> bool {
        let hir = self.hir;
        let file = |d: DefId| match hir.def(d) {
            hir::Def::Fn(f) => Some(f.span.file),
            _ => None,
        };
        super::record::answer("generated_code", d, |o| {
            let at = file(d);
            at.is_some() && hir.generated().all(o).any(|(_, &g)| file(g) == at)
        })
    }

    /// Does each object of `d` carry its own key order, in a word after its presence flags
    /// (`order_slot`, module docs)?
    pub(super) fn per_object(&mut self, d: DefId) -> bool {
        crate::lower::record::answer("per_object", d, |o| self.find_per_object(d, o))
    }

    fn find_per_object(&mut self, d: DefId, o: Overview<'_>) -> bool {
        let hir = self.hir;
        let orders = self.key_orders.get_or_insert_with(|| key_orders(hir, o));
        orders.per_object(d)
    }
}

/// The entry of a literal in a question's answer: the types of a spread's plan as such.
pub(in crate::lower) fn say_order(order: &Option<Vec<u32>>) -> Said {
    let Some(order) = order else {
        return Said::List(vec![]);
    };
    let mut all: Vec<Said> = order.iter().map(|n| Said::Num(u64::from(*n))).collect();
    for i in velt_sema::key_order::order_types(order) {
        all[i] = Said::Def(DefId(order[i]));
    }
    Said::List(vec![Said::List(all)])
}
