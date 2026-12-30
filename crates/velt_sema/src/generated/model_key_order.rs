//! The key order (`crate::key_order`, #1593) the generators' model gives a type, and whether its
//! objects may have keys it lacks (`crate::extra_keys`, #5360).

use super::model::Builder;
use crate::ctx::Ctx;
use crate::extra_keys::twin_of;
use crate::hir::DefId;
use crate::key_order::KeyOrders;

impl Builder {
    /// May an object of type `d` have keys the type lacks, of `d` or what `readonly::erase` makes
    /// it? A class's instances are asked about before (`Ctx::may_gain_field`, which notes a no).
    pub(super) fn keeps_keys(&mut self, cx: &mut Ctx, d: DefId) -> bool {
        let keepers = (self.keepers).get_or_insert_with(|| crate::body::lazy_std::live_keepers(cx));
        keepers.contains(&d) || twin_of(cx, d).is_some_and(|t| keepers.contains(&t))
    }

    /// The order the keys of struct or object type `d` are listed in, as lowering lists them
    /// (`ModelType::key_order`): the program's literals' orders, merged for the type `d` is
    /// erased to (velt_sema `readonly`), whose fields are `d`'s by name.
    pub(super) fn key_order(&mut self, cx: &Ctx, d: DefId) -> (Vec<u32>, bool) {
        let twin_of = |x: DefId| twin_of(cx, x);
        let n = cx.key_orders.len() + cx.anon.len();
        if self.key_orders.as_ref().is_none_or(|(m, _)| *m != n) {
            self.key_orders = Some((n, agreed(cx, &cx.key_orders)));
        }
        let Some((_, orders)) = &self.key_orders else {
            return (vec![], false);
        };
        let t = twin_of(d).unwrap_or(d);
        (cx.for_reload.model_orders.borrow_mut()).insert(t, one_of(orders, t));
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

/// The orders the program's literals write each type's keys in (`noted`: `Ctx::key_orders`), merged.
fn agreed(cx: &Ctx, noted: &[(DefId, Vec<u32>)]) -> KeyOrders {
    let mut entries = crate::alike_orders::model_orders(cx, noted, |x| twin_of(cx, x));
    entries.extend(crate::key_order_shapes::shape_orders(cx, &entries));
    let fields = |x: DefId| cx.adt(x).map_or(0, |a| a.fields.len());
    let eligible = |x: DefId| crate::key_order::may_carry_order_in(cx, x);
    crate::key_order::key_orders_in(cx, &entries, fields, eligible)
}

fn one_of(orders: &KeyOrders, d: DefId) -> (Vec<u32>, bool) {
    let order = orders.of(d).map(<[u32]>::to_vec);
    (order.unwrap_or_default(), orders.per_object(d))
}

/// Would a generator be told another order of a type than in the check `cx` is a copy of, whose generated code it
/// has? A literal edited since may write its keys otherwise.
pub(crate) fn model_orders_differ(cx: &Ctx) -> bool {
    let asked = cx.for_reload.model_orders.borrow();
    !asked.is_empty() && {
        let now = agreed(cx, &cx.key_orders);
        asked.iter().any(|(d, was)| one_of(&now, *d) != *was)
    }
}

/// Do the literals of a program with the types of `cx` agree on the same orders where they write their keys as `a` says
/// and as `b` does?
pub(crate) fn same_orders(cx: &Ctx, a: &[(DefId, Vec<u32>)], b: &[(DefId, Vec<u32>)]) -> bool {
    agreed(cx, a) == agreed(cx, b)
}
