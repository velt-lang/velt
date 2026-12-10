//! The fields of a dynamic type that crossing objects hold (#4688): what the program stores in them
//! (`super::graph`'s `fields`) crosses with the objects.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;

use super::graph::{untraced_field, Graph, Why, CROSSES};
use super::{types, Propagation};

impl Propagation {
    /// What the program stores in the dynamic fields of crossing objects crosses with them; whether
    /// a flag changed.
    pub(super) fn cross_fields(&mut self, cx: &Ctx, g: &Graph, dynamic: types::Dynamic) -> bool {
        let mut changed = false;
        let mut fields: FxHashMap<String, Why> = FxHashMap::default();
        for (name, w) in dynamic.fields {
            let best = fields.entry(name).or_insert(w);
            if w.before(best, cx) {
                *best = w;
            }
        }
        let mut fields: Vec<(String, Why)> = fields.into_iter().collect();
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, w) in fields {
            // With no store of its own, only what an `any`'s member took (`Graph::any_stores`).
            let own = g.dyn_fields.get(&name);
            for &n in own.map(std::slice::from_ref).unwrap_or(&g.any_stores) {
                if self.flags[n] & CROSSES == 0 {
                    self.set(n, CROSSES, Some(w));
                    if untraced_field(cx, g, n) {
                        self.dynamic.push(w);
                    }
                    changed = true;
                }
            }
        }
        self.dynamic.extend(dynamic.holders);
        changed
    }
}
