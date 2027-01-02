//! Does an edit change what can throw, of what the code that stays is compiled for (kept.rs)?

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use velt_sema::hir::{Def, DefId, Program, TyId, TyTable};

use super::super::Cx;
use super::{CanThrow, Made};

/// What a function made a value says of the values of its type. The number is a generator
/// function's, which is asked about its own steps too (`Cx::steps_throw`).
type Says<'a> = (TyId, bool, &'a [TyId], Option<DefId>);

/// Who may hold an answer about a function of a reload's program ([`Cx::reached`]).
#[derive(PartialEq)]
pub(in crate::lower) enum Reached {
    /// Callers compiled in the version before.
    Before,
    /// Nobody, or code that was compiled for the answers it has again.
    Newly,
    /// Code of an earlier version, compiled for others.
    Otherwise,
}

/// What is said of one function by its number, for its callers and itself.
#[derive(PartialEq, Default)]
pub(in crate::lower) struct OfOne {
    throws: bool,
    body: bool,
    plain: bool,
    by: Vec<TyId>,
}

impl Cx<'_> {
    /// Who holds an answer about `d`: nobody where no live code reached it in the program before, `old`, or none
    /// does in this one (`Program::unchecked`). What std has and a program doesn't use is there without its code,
    /// and throws nothing: a first call of it is compiled for what it throws now. What was said of one that live
    /// code left is noted, as what was compiled for it stays, and compared when it is reached again.
    pub(in crate::lower) fn reached(
        &mut self,
        d: DefId,
        old: &Program,
        (before, now): (&CanThrow, &CanThrow),
    ) -> Reached {
        let same = match (
            old.unchecked.contains(&d),
            self.hir.unchecked().contains(&d),
        ) {
            (false, false) => return Reached::Before,
            (true, true) => true,
            (false, true) => {
                self.throws_left.insert(d, before.of_one(d));
                true
            }
            (true, false) => match self.throws_left.remove(&d) {
                Some(was) => was == now.of_one(d),
                // Without a note no answer of it may be about.
                None => !self.instances_throw.keys().any(|(of, _)| *of == d),
            },
        };
        match same {
            true => Reached::Newly,
            false => Reached::Otherwise,
        }
    }
}

impl CanThrow {
    fn of_one(&self, d: DefId) -> OfOne {
        OfOne {
            throws: self.fns.get(d.0 as usize) == Some(&true),
            body: self.bodies.contains(&d),
            plain: self.plain.contains(&d),
            by: self.by.get(&d).cloned().unwrap_or_default(),
        }
    }

    /// What `new` answers otherwise than this of a function this knows, by name, if anything.
    /// `p` is the program of `new`, `again` (sorted) are the definitions whose code may be another in
    /// it. A closure is known to the function that makes it alone, which is lowered again where it
    /// makes others now: the number of one says nothing, as it may be another closure's. Not of one a
    /// module constant holds (`shared`), which functions of other files call by its name. Nor is anything
    /// asked of those `reached` (sorted, [`Reached::Newly`]).
    pub(in crate::lower) fn other_answers(
        &self,
        new: &CanThrow,
        (p, types): (&Program, &mut TyTable),
        again: &[DefId],
        shared: &FxHashSet<DefId>,
        reached: &[DefId],
    ) -> Option<String> {
        let closure = |d: DefId| {
            let made = |f: &velt_sema::hir::FnDef| f.name.contains("::{closure#");
            match p.defs.get(d.0 as usize) {
                Some(Def::Fn(f)) => made(f),
                // One that is gone (`velt_sema::KeptCheck::align`).
                d => matches!(d, Some(Def::Absent)),
            }
        };
        let own = |d: DefId| {
            reached.binary_search(&d).is_ok()
                || again.binary_search(&d).is_ok() && closure(d) && !shared.contains(&d)
        };
        let same_but_own = |was: &FxHashSet<DefId>, is: &FxHashSet<DefId>| {
            was.symmetric_difference(is).all(|&d| own(d))
        };
        let known = |d: DefId| (d.0 as usize) < self.fns.len();
        let same_closures = (self.closures.iter())
            .all(|(d, t)| own(*d) || new.closures.get(d) == Some(t))
            && (new.closures.keys())
                .all(|&d| self.closures.contains_key(&d) || !known(d) || own(d));
        let same_by = (self.by.iter()).all(|(d, t)| own(*d) || new.by.get(d) == Some(t))
            && (new.by.keys()).all(|&d| self.by.contains_key(&d) || !known(d) || own(d));
        // Of a generator function that is asked about its own steps too, or of all that are made values.
        let said = |of: &'_ CanThrow, all: bool| -> BTreeSet<String> {
            let says = |m: &'_ Made| -> Option<String> {
                let its = (m.generator && !own(m.of)).then_some(m.of);
                let says: Says<'_> = (m.ty, m.throws, &m.by, its);
                let nothing = !m.throws && m.by.is_empty() || !all;
                (!nothing || its.is_some()).then(|| format!("{says:?}"))
            };
            of.made.iter().filter_map(says).collect()
        };
        let same_values = said(self, true) == said(new, true)
            || said(self, false) == said(new, false) && self.same_values(new, p, types);
        let other = (0..self.fns.len())
            .find(|&i| self.fns.get(i) != new.fns.get(i) && !own(DefId(i as u32)));
        if let Some(i) = other {
            let name = match p.defs.get(i) {
                Some(Def::Fn(f)) => &f.name,
                _ => "one that is gone",
            };
            let now = if self.fns[i] { "nothing" } else { "something" };
            return Some(format!("functions: `{name}` throws {now} now"));
        }
        let same = [
            ("calls of what is given", same_by),
            ("slots", self.slots == new.slots),
            ("plain functions", same_but_own(&self.plain, &new.plain)),
            ("accessors", self.views == new.views),
            ("traps", self.traps == new.traps),
            (
                "arrays that may be views",
                (self.arrays, &self.standing.arrays) == (new.arrays, &new.standing.arrays),
            ),
            (
                "records that may be views",
                (self.records, &self.standing.records) == (new.records, &new.standing.records),
            ),
            ("a proxy's code", self.trapped == new.trapped),
            (
                "proxies in an `any`",
                (self.proxy_in_any, self.trap_in_any) == (new.proxy_in_any, new.trap_in_any),
            ),
            ("members of an `any`", self.held == new.held),
            ("texts", self.texts == new.texts),
            ("async functions", same_but_own(&self.bodies, &new.bodies)),
            (
                "closures",
                same_closures && same_but_own(&self.by_name, &new.by_name),
            ),
            ("function values", same_values),
            ("values of the hooks", same_set(&self.raw, &new.raw)),
            (
                "promises",
                match (&self.promises, &new.promises) {
                    (Some(was), Some(is)) => same_set(was, is),
                    (was, is) => was == is,
                },
            ),
        ];
        let others = same.into_iter().filter(|(_, same)| !same);
        let others: Vec<&str> = others.map(|(of, _)| of).collect();
        (!others.is_empty()).then(|| others.join(", "))
    }

    /// Is every answer given of the values of a type (`CanThrow::value`) `new`'s too? More functions are made
    /// values: what other code was compiled for is what it asked of the types it has.
    fn same_values(&self, new: &CanThrow, p: &Program, types: &mut TyTable) -> bool {
        let mut asked: Vec<(TyId, bool)> = self
            .values
            .borrow()
            .iter()
            .map(|(t, yes)| (*t, *yes))
            .collect();
        asked.sort_unstable();
        asked
            .into_iter()
            .all(|(t, was)| new.value(p, types, t) == was)
    }
}

/// Have the two the same members, in any order?
fn same_set(was: &[TyId], is: &[TyId]) -> bool {
    let set = |of: &[TyId]| of.iter().copied().collect::<FxHashSet<_>>();
    set(was) == set(is)
}
