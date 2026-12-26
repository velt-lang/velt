//! Which globals the program assigns as a whole, kept by the definition whose code assigns them.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, ExprKind as E};

use super::{walk_writes_of, Cx, Overview, Whole};
use crate::lower::record;

/// The globals some function body or global initializer assigns as a whole (one walk over the
/// program, only for a program with module state).
#[derive(Default)]
pub(in crate::lower) struct Reassigned {
    all: FxHashSet<hir::DefId>,
    /// Those the code of each definition assigns, for a reload to read some again.
    by: FxHashMap<hir::DefId, Vec<hir::DefId>>,
}

/// The same globals, whoever assigns them.
impl PartialEq for Reassigned {
    fn eq(&self, other: &Reassigned) -> bool {
        self.all == other.all
    }
}

impl Reassigned {
    pub(in crate::lower) fn of(hir: Whole<'_>, o: Overview<'_>) -> Reassigned {
        let mut out = Reassigned::default();
        let n = hir.all_defs(o).len() as u32;
        out.read((hir, o), (0..n).map(hir::DefId));
        out.all = out.by.values().flatten().copied().collect();
        out
    }

    /// Of the program at hand, in which only the definitions `again` may do something else: are
    /// they the same?
    pub(in crate::lower) fn read_again(
        &mut self,
        whole: (Whole<'_>, Overview<'_>),
        again: &[hir::DefId],
    ) -> bool {
        again.iter().for_each(|d| {
            self.by.remove(d);
        });
        self.read(whole, again.iter().copied());
        let now: FxHashSet<_> = self.by.values().flatten().copied().collect();
        now == self.all
    }

    fn read(
        &mut self,
        (hir, o): (Whole<'_>, Overview<'_>),
        defs: impl Iterator<Item = hir::DefId>,
    ) {
        if hir.module_state().is_none() {
            return;
        }
        for d in defs {
            walk_writes_of((hir, o), d, &mut |e| {
                if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
                    if let E::Global(g) = place.kind {
                        self.by.entry(d).or_default().push(g);
                    }
                }
            });
        }
    }
}

impl Cx<'_> {
    /// The globals some code assigns as a whole ([`Reassigned`]), once asked.
    pub(in crate::lower) fn reassigned(&mut self) -> &FxHashSet<hir::DefId> {
        let hir = self.hir;
        &(self.reassigned_slots)
            .get_or_insert_with(|| record::table(|o| Reassigned::of(hir, o)))
            .all
    }
}
