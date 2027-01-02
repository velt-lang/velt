//! The order the object literals of a program write their keys in, for a save that seems to change nothing else
//! (`crate::kept_literals`): no checked body says it, and the program lists an object's keys by it.

use rustc_hash::FxHashMap;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::DefId;

/// The orders the object literals of a program write their keys in, which no body says: by type, and those of the
/// literals with one of their own, with where they stand (`Ctx::key_orders`, `Ctx::literal_orders`).
#[derive(Clone)]
pub(crate) struct Orders {
    pub types: Vec<(DefId, Vec<u32>)>,
    literals: Vec<(Span, Vec<u32>)>,
}

impl Orders {
    pub fn of(cx: &Ctx) -> Orders {
        let mut types = cx.key_orders.clone();
        types.sort_unstable();
        let mut literals = cx.literal_orders.clone();
        literals.sort_unstable_by_key(place_and_order);
        Orders { types, literals }
    }

    /// What is other in `now`, where the places `moved` tells are others: the entries of literals that are gone and
    /// those that came. Two literals of one type may each have the order the other had.
    pub fn others(mut self, now: &Orders, moved: &FxHashMap<Span, Span>) -> OwnOrders {
        for (s, _) in &mut self.literals {
            *s = moved.get(s).copied().unwrap_or(*s);
        }
        let of = |all: &[(Span, Vec<u32>)]| -> rustc_hash::FxHashSet<(Span, Vec<u32>)> {
            all.iter().cloned().collect()
        };
        let (was, is) = (of(&self.literals), of(&now.literals));
        let only = |a: &rustc_hash::FxHashSet<(Span, Vec<u32>)>, b: &rustc_hash::FxHashSet<_>| {
            let mut only: Vec<_> = a.difference(b).cloned().collect();
            only.sort_unstable_by_key(place_and_order);
            only
        };
        OwnOrders {
            gone: only(&was, &is),
            come: only(&is, &was),
        }
    }
}

/// What a save changes of the orders single literals have of their own, by where the literals are then.
#[derive(Default)]
pub(crate) struct OwnOrders {
    pub gone: Vec<(Span, Vec<u32>)>,
    pub come: Vec<(Span, Vec<u32>)>,
}

pub(crate) fn place_and_order((s, order): &(Span, Vec<u32>)) -> (u32, u32, u32, Vec<u32>) {
    (s.file.0, s.lo, s.hi, order.clone())
}
