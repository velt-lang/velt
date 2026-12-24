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

impl Ctx<'_> {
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
