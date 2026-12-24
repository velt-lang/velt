//! The seeds name definitions by the `DefId`s of the check before, with their declaration spans.
//! In a check of both units in one context (`VELT_UNITS=1`) the program's definitions follow
//! std's, and how many std's bodies make (their closures) may change from one round to the next,
//! so the program's `DefId`s all move by the same number. A seed left with its old `DefId` names
//! another definition: it was dropped (`Ctx::unport`), the round found its type again under the
//! new `DefId`, and the sets held both as two types. Each such round added nothing new, and the
//! inference stopped rounds short of where a whole-program check gets (#5340).
//!
//! [`Ctx::move_seed_defs`] moves them before the program is collected, not after: a signature
//! reads its sites' sets while it is resolved. Moved later, a set would be missing from the
//! signature but present among the sets found, so the closure that throws it would add nothing,
//! and its use would be reported in place of being checked again.

use super::*;
use crate::ctx::def_table::DefTable;
use crate::defs::DefInfo;

/// A function's definition by where it is declared: `None` for a place that two have.
type ByPlace = FxHashMap<Span, Option<DefId>>;

impl Ctx<'_> {
    /// The definitions of this check, from `from` on, are collected: what the check before found
    /// the program's functions throw (`FnTypeSeeds::hints`) follows each to its `DefId` here. A
    /// union of errors made while a signature is resolved is a definition too, so where a set of
    /// errors has grown, the functions collected after it have other ids than in the check before,
    /// and a hint left where it was is another function's (#6326).
    pub(crate) fn move_hints(&mut self, from: usize) {
        let stays = |s: &FnTypeSeeds| {
            let here = |d: DefId, at: Span| self.def_spans.get(d.0 as usize) == Some(&at);
            s.hints.iter().all(|(d, h)| here(*d, h.0))
        };
        if stays(&self.fn_sites.seeds) && stays(&self.fn_sites.found) {
            return;
        }
        let mut places = ByPlace::default();
        for i in from..self.info.len() {
            if matches!(&self.info[i], DefInfo::Fn(f) if f.source.is_some()) {
                let d = DefId(i as u32);
                let place = places.entry(self.def_spans[i]);
                place.and_modify(|p| *p = None).or_insert(Some(d));
            }
        }
        self.fn_sites.seeds.move_hints(&places, &self.def_spans);
        self.fn_sites.found.move_hints(&places, &self.def_spans);
    }

    /// The program's definitions start at `from` in this check: move those the seeds and the
    /// sets found so far name there from where they started in the check before (module docs).
    /// `unport` still compares the declaration spans.
    pub(crate) fn move_seed_defs(&mut self, from: usize) {
        let from = from as u32;
        self.fn_sites.seeds.move_defs(from);
        self.fn_sites.found.move_defs(from);
    }
}

impl FnTypeSeeds {
    /// [`Ctx::move_hints`]: a hint whose place no function has now, or two have, goes.
    fn move_hints(&mut self, places: &ByPlace, spans: &DefTable<Span>) {
        let hints = std::mem::take(&mut self.hints);
        let to = |d: DefId, at: Span| match spans.get(d.0 as usize) == Some(&at) {
            true => Some(d),
            false => places.get(&at).copied().flatten(),
        };
        self.hints = (hints.into_iter())
            .filter_map(|(d, h)| Some((to(d, h.0)?, h)))
            .collect();
    }

    /// Name the program's definitions, which started at `program_from`, as starting at `from`.
    /// What std's bodies added to the sets in this check names std's collected definitions,
    /// which come before both.
    fn move_defs(&mut self, from: u32) {
        let Some(old) = self.program_from.replace(from).filter(|&o| o != from) else {
            return;
        };
        let to = |d: DefId| match d.0.checked_sub(old) {
            Some(n) => DefId(from + n),
            None => d,
        };
        let sets = (self.sites.values_mut())
            .chain(self.hints.values_mut().map(|h| &mut h.1))
            .chain(self.part_slots.values_mut())
            .chain(self.slots.values_mut().map(|h| &mut h.1));
        for p in sets.flatten().chain(self.origins.members_mut()) {
            p.move_defs(&to);
        }
        let hints = std::mem::take(&mut self.hints);
        self.hints = hints.into_iter().map(|(d, h)| (to(d), h)).collect();
        let slots = std::mem::take(&mut self.slots);
        self.slots = (slots.into_iter())
            .map(|((d, i), h)| ((to(d), i), h))
            .collect();
    }
}

impl Portable {
    /// Name each definition `d` in this type `to(d)`.
    fn move_defs(&mut self, to: &impl Fn(DefId) -> DefId) {
        match self {
            Portable::Leaf(_) => {}
            Portable::Def(d, _, args) | Portable::Dyn(d, _, args) => {
                *d = to(*d);
                for a in args {
                    a.move_defs(to);
                }
            }
            Portable::Array(e, _) | Portable::Option(e, _) => e.move_defs(to),
        }
    }
}
