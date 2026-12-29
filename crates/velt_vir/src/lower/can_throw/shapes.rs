//! Sema's object types and unions by their canonical members. Its tables name the members' types
//! as sema has them, and a function type in them may say "throws" where none of its values does:
//! lowering's canonical type says so, and would not find the shape.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::expansive_types::mentions_one;
use velt_sema::hir::{DefId, TyId};

use crate::lower::Cx;

/// How often the shapes are named again: a member may itself be such a shape.
const ROUNDS: usize = 4;

type Fields = Vec<(String, TyId, bool, bool)>;

/// The definitions of the shapes whose members' canonical types aren't sema's.
#[derive(Default, PartialEq)]
pub(in crate::lower) struct AnsweredShapes {
    objects: FxHashMap<Fields, DefId>,
    unions: FxHashMap<Vec<TyId>, DefId>,
}

impl Cx<'_> {
    /// Finds [`AnsweredShapes`], before any type is asked for: canonical types depend on them.
    /// `endless`: the definitions whose types never end (velt_sema `expansive_types.rs`). A shape
    /// that has one is left out: nothing uses it, and it has no canonical type to come to.
    pub(in crate::lower) fn find_answered_shapes(&mut self, endless: &FxHashSet<DefId>) {
        let (hir, o) = (self.hir, crate::lower::record::between());
        let ends = |cx: &Self, t: TyId| endless.is_empty() || !mentions_one(&cx.types, t, endless);
        // (The types made canonical here are numbered as they come: in one order.)
        let mut objects: Vec<_> = hir.anon_shapes().all(o).collect();
        objects.sort_unstable_by_key(|(_, d)| d.0);
        let mut unions: Vec<_> = hir.union_shapes().all(o).collect();
        unions.sort_unstable_by_key(|(_, d)| d.0);
        let mark = self.unreduced.len();
        for _ in 0..ROUNDS {
            let mut found = AnsweredShapes::default();
            // Of two definitions of one shape the first stands for both, whatever the order here.
            let first = |at: &mut DefId, d: DefId| *at = (*at).min(d);
            for (key, &d) in &objects {
                if !key.iter().all(|f| ends(self, f.1)) {
                    continue;
                }
                let of = |cx: &mut Self, f: &(String, TyId, bool, bool)| {
                    (f.0.clone(), cx.canon(f.1), f.2, f.3)
                };
                let own: Fields = key.iter().map(|f| of(self, f)).collect();
                if own != **key {
                    first(found.objects.entry(own).or_insert(d), d);
                }
            }
            for (key, &d) in &unions {
                if !key.iter().all(|&t| ends(self, t)) {
                    continue;
                }
                let mut own: Vec<TyId> = key.iter().map(|&t| self.canon(t)).collect();
                own.sort_unstable();
                own.dedup();
                if own != **key {
                    first(found.unions.entry(own).or_insert(d), d);
                }
            }
            let same = found == self.answered_shapes;
            self.answered_shapes = found;
            if same {
                break;
            }
            // What was made canonical without them may have taken another definition.
            self.anon = Default::default();
        }
        // A type no code has is no error: one that some has is asked for again.
        if self.unreduced.len() > mark {
            self.unreduced.truncate(mark);
            self.anon = Default::default();
        }
    }

    /// Sema's anonymous def with exactly these (canonical) fields, if lowering sees one.
    pub(in crate::lower) fn concrete_anon(&self, key: &Fields) -> Option<DefId> {
        let known = self.hir.anon_shapes().get(key).copied();
        known.or_else(|| self.answered_shapes.objects.get(key).copied())
    }

    /// Sema's union of exactly these (canonical) members, sorted.
    pub(in crate::lower) fn concrete_union(&self, members: &Vec<TyId>) -> Option<DefId> {
        let known = self.hir.union_shapes().get(members).copied();
        known.or_else(|| self.answered_shapes.unions.get(members).copied())
    }
}
