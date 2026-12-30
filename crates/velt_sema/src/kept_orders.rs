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
    types: Vec<(DefId, Vec<u32>)>,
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

    /// Are they `now`, where the places `moved` tells are others? Two literals of one type may each have the order
    /// the other had.
    pub fn are(mut self, now: &Orders, moved: &FxHashMap<Span, Span>) -> bool {
        for (s, _) in &mut self.literals {
            *s = moved.get(s).copied().unwrap_or(*s);
        }
        self.literals.sort_unstable_by_key(place_and_order);
        self.types == now.types && self.literals == now.literals
    }
}

fn place_and_order((s, order): &(Span, Vec<u32>)) -> (u32, u32, u32, Vec<u32>) {
    (s.file.0, s.lo, s.hi, order.clone())
}
