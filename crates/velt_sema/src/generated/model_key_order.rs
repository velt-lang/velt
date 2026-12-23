//! The key order (`crate::key_order`, #1593) the generators' model gives a type, and whether its
//! objects may have keys it lacks (`crate::extra_keys`, #5360).

use super::model::Builder;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId};

/// The twin `readonly::erase` gives `d`, also one holding read-only arrays.
fn twin_of(cx: &Ctx, d: DefId) -> Option<DefId> {
    let t = cx.readonly_twins.get(&d).map(|t| t.0);
    let t = t.map(|t| cx.array_twins.get(&t).copied().unwrap_or(t));
    t.or_else(|| cx.array_twins.get(&d).copied())
}

impl Builder {
    /// May an object of type `d` have keys the type lacks, of `d` or what `readonly::erase` makes
    /// it?
    pub(super) fn keeps_keys(&mut self, cx: &mut Ctx, d: DefId) -> bool {
        let keepers = (self.keepers).get_or_insert_with(|| crate::body::lazy_std::live_keepers(cx));
        keepers.contains(&d) || twin_of(cx, d).is_some_and(|t| keepers.contains(&t))
    }

    /// The order the keys of struct or object type `d` are listed in, as lowering lists them
    /// (`ModelType::key_order`): the program's literals' orders, merged for the type `d` is
    /// erased to (velt_sema `readonly`), whose fields are `d`'s by name.
    pub(super) fn key_order(&mut self, cx: &Ctx, d: DefId) -> (Vec<u32>, bool) {
        // A class's objects may carry their own order without any literal (key_order.rs).
        if cx.key_orders.is_empty() && cx.adt(d).is_none_or(|a| a.kind != AdtKind::Class) {
            return (vec![], false);
        }
        let twin_of = |x: DefId| twin_of(cx, x);
        let n = cx.key_orders.len() + cx.anon.len();
        if self.key_orders.as_ref().is_none_or(|(m, _)| *m != n) {
            let mut entries = crate::alike_orders::model_orders(cx, twin_of);
            entries.extend(crate::key_order_shapes::shape_orders(cx, &entries));
            let fields = |x: DefId| cx.adt(x).map_or(0, |a| a.fields.len());
            let eligible = |x: DefId| crate::key_order::may_carry_order_in(cx, x);
            let orders = crate::key_order::key_orders_in(cx, &entries, fields, eligible);
            self.key_orders = Some((n, orders));
        }
        let Some((_, orders)) = &self.key_orders else {
            return (vec![], false);
        };
        let t = twin_of(d).unwrap_or(d);
        // The word holds the field indices of the type lowering lays out, `t`, whose fields are
        // `d`'s in the same order.
        if orders.per_object(t) {
            return (vec![], true);
        }
        let Some(order) = orders.of(t) else {
            return (vec![], false);
        };
        if t == d {
            return (order.to_vec(), false);
        }
        // The twin's indices, as `d`'s fields by name.
        let (Some(a), Some(b)) = (cx.adt(d), cx.adt(t)) else {
            return (vec![], false);
        };
        let mapped: Option<Vec<u32>> = (order.iter())
            .map(|&i| {
                let name = &b.fields.get(i as usize)?.name;
                a.fields
                    .iter()
                    .position(|f| f.name == *name)
                    .map(|k| k as u32)
            })
            .collect();
        let mapped = mapped.filter(|m| m.len() == a.fields.len());
        (mapped.unwrap_or_default(), false)
    }
}
