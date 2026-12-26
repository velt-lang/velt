//! Items passed to `push`, `unshift` and `splice` of an array held as `any` (any_builtin.rs):
//! an array of another element type becomes the array type of the elements as a view
//! (array_view.rs), a tuple or an array the tuple type (tuple_view.rs). std's body of the method
//! converts them, and a conversion in std makes no view type, so the method's glue records the
//! types here.
//!
//! A view type costs each typed read a test, so a recorded one becomes a view type only where the
//! program holds an array or tuple of another type as `any` that could be the item: a program
//! that pushes values of the elements' own type is compiled as before.

use velt_sema::hir::{TyId, TyKind};

use super::Cx;

impl Cx<'_> {
    /// Record the array and tuple types an item of type `e` converts to, also behind `null` and in
    /// a union.
    pub(super) fn note_item_views(&mut self, e: TyId) {
        let (mut work, mut i) = (vec![e], 0);
        while i < work.len() {
            let t = work[i];
            i += 1;
            let parts = match self.raw_kind(t).clone() {
                TyKind::Array(_) | TyKind::Tuple(_) => {
                    self.facts.item_views.insert(t);
                    continue;
                }
                TyKind::Option(x, _) => vec![x],
                TyKind::Adt(d, _) if self.is_union(t) => (0..self.enum_def(d).variants.len())
                    .flat_map(|v| self.variant_tys(t, v as u32))
                    .collect(),
                _ => continue,
            };
            for p in parts {
                if !work.contains(&p) {
                    work.push(p);
                }
            }
        }
    }

    /// Make the types recorded by [`Self::note_item_views`] targets of a conversion where another
    /// array or tuple held as `any` could be the item (module docs).
    pub(super) fn close_item_views(&mut self) {
        if self.facts.item_views.is_empty() {
            return;
        }
        let mut items: Vec<TyId> = self.facts.item_views.iter().copied().collect();
        items.sort_unstable_by_key(|t| t.0);
        let held: Vec<TyId> = (self.facts.dyn_types.iter().copied())
            .filter(|&t| matches!(self.raw_kind(t), TyKind::Array(_) | TyKind::Tuple(_)))
            .collect();
        // The program's code calls the method, whatever was lowered last.
        let def = self.cur_def.take();
        for t in items {
            if held.iter().any(|&s| s != t && self.may_become(s, t)) {
                match self.raw_kind(t) {
                    TyKind::Array(_) => self.note_array_view(t),
                    _ => self.note_tuple_view(t),
                }
            }
        }
        self.cur_def = def;
    }

    /// Could an array or tuple of type `s` be the item of the array or tuple type `t`? Not one of
    /// arrays only (the array that `push` is called on) where `t` has no element that is one.
    fn may_become(&self, s: TyId, t: TyId) -> bool {
        let of_arrays = self.item_types(s).iter().all(|&e| match self.raw_kind(e) {
            TyKind::Option(x, _) => self.is_list(*x),
            _ => self.is_list(e),
        });
        !of_arrays || self.item_types(t).iter().any(|&e| self.takes_list(e))
    }

    /// The element types of the array or tuple type `t`.
    fn item_types(&self, t: TyId) -> Vec<TyId> {
        match self.raw_kind(t) {
            TyKind::Array(e) => vec![*e],
            TyKind::Tuple(es) => es.clone(),
            _ => vec![],
        }
    }

    fn is_list(&self, t: TyId) -> bool {
        matches!(self.raw_kind(t), TyKind::Array(_) | TyKind::Tuple(_))
    }

    /// May a value of type `t` be an array? Not a number, a string or another single value.
    fn takes_list(&self, t: TyId) -> bool {
        match self.raw_kind(t) {
            TyKind::Option(x, _) => self.takes_list(*x),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => false,
            _ => true,
        }
    }
}
