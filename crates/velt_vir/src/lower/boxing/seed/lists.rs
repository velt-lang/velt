//! The type arguments generic function values and generic interface methods are called with
//! (glue/generic_slots.rs), which `velt dev` hands on: from the pass that sees every module constant to
//! those that leave out what nothing reads (module_state/unread.rs), and from a version, or a start, to the
//! next. Each table of such a slot has an entry for each, so an edit that is the first to read a
//! constant, whose code makes such a call, finds the running program's tables as it needs them.

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::names::Names;
use super::CountedSeed;
use crate::lower::glue::SlotKey;
use crate::lower::Cx;

/// A slot by its interface's name, type arguments and number, and the lists of its tables, in order.
pub(super) type SlotLists = (String, Vec<String>, u32, Vec<Vec<String>>);

impl Cx<'_> {
    /// The lists of this lowering, by name, in `velt dev`.
    pub(super) fn lists_named(&self, names: &Names) -> Vec<SlotLists> {
        let name = |ts: &[TyId]| -> Vec<String> {
            ts.iter().map(|&t| self.seed_type_name(t, names)).collect()
        };
        let named = |((iface, args, slot), lists): (SlotKey, Vec<Vec<TyId>>)| {
            let iface = self.seed_def_name(iface, names)?;
            let lists = lists.iter().map(|l| name(l)).collect();
            Some((iface, name(&args), slot, lists))
        };
        let mut all: Vec<SlotLists> = (self.slot_lists().into_iter()).filter_map(named).collect();
        all.sort();
        all
    }

    /// Every type of the lists.
    pub(super) fn list_types(&self) -> Vec<TyId> {
        let lists = self.slot_lists().into_iter();
        let types = lists
            .flat_map(|((_, args, _), lists)| args.into_iter().chain(lists.into_iter().flatten()));
        types.collect()
    }

    /// Starts with the lists of `seed`, as far as this program has their types: a list left out makes a
    /// table another, which a running program doesn't take.
    pub(super) fn lists_of(
        &mut self,
        seed: &CountedSeed,
        defs: &FxHashMap<String, Vec<DefId>>,
        tys: &FxHashMap<String, Vec<TyId>>,
    ) {
        let one = |name: &String| match tys.get(name).map(Vec::as_slice) {
            Some([t]) => Some(*t),
            _ => None,
        };
        let types = |names: &[String]| names.iter().map(one).collect::<Option<Vec<TyId>>>();
        let mut found = vec![];
        for (iface, args, slot, lists) in &seed.lists {
            let Some([iface]) = defs.get(iface).map(Vec::as_slice) else {
                continue;
            };
            if let Some(args) = types(args) {
                let lists = lists.iter().filter_map(|l| types(l)).collect();
                found.push(((*iface, args, *slot), lists));
            }
        }
        self.take_slot_lists(found);
    }
}
