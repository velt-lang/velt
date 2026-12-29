//! Hints between checks: what one check inferred a recursive function, or a call through an
//! interface slot without a `throws` clause, throws, kept for the next check
//! ([`FnTypeSeeds::hints`], [`FnTypeSeeds::slots`]), where a call whose callee is still being
//! checked counts it.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

use super::fn_types::Portable;

impl Ctx<'_> {
    /// Keep the error types this check inferred for the next check, when there is one.
    pub(crate) fn record_recursion_hints(&mut self, fns: &[DefId]) {
        if !self.fn_sites.again() {
            return;
        }
        for &d in fns {
            if !self.collected(d) {
                continue;
            }
            let Some(t) = self.fn_throws(d) else {
                continue;
            };
            let ms: Option<Vec<Portable>> = (self.error_members(t).into_iter())
                .map(|m| self.port(m, 0))
                .collect();
            if let Some(ms) = ms {
                let span = self.def_spans[d.0 as usize];
                self.fn_sites.found.hints.insert(d, (span, ms));
            }
        }
    }

    /// A type built while a body was checked (a generator's or a function value's, a `catch`
    /// variable's) missed what a function in a recursion throws, because that function's body
    /// was still being checked. Keep what the functions `srcs` call (through any depth of calls)
    /// throw in the final inference for the next check, where a call to one whose body is
    /// still being checked counts it ([`Ctx::recursion_hint`]), as TypeScript has no error
    /// types to annotate. True when the program is checked again for it.
    ///
    /// `seen` holds the functions an earlier call of the same throw checks walked: their hints
    /// are kept, with those of every function they call, and adding them again finds nothing
    /// new. So the checks of a deep chain walk it once between them, not once each.
    pub(crate) fn recursion_found_late(
        &mut self,
        srcs: &[crate::defs::ThrowSrc],
        seen: &mut FxHashSet<DefId>,
    ) -> bool {
        if self.fn_sites.last {
            return false;
        }
        let mut grew = false;
        let mut todo = srcs.to_vec();
        while let Some(s) = todo.pop() {
            let crate::defs::ThrowSrc::Call(d, ..) = s else {
                continue;
            };
            if !self.collected(d) || !seen.insert(d) {
                continue;
            }
            #[cfg(test)]
            super::walk_tests::count_late();
            let Some(f) = self.try_fn(d) else {
                continue;
            };
            if f.declared_throws.is_some_and(|t| !t.from_body) {
                continue;
            }
            todo.extend(f.throw_srcs.iter().cloned());
            if let Some(t) = self.fn_throws(d) {
                if self.add_recursion_hint(d, t) {
                    grew = true;
                    let what = format!("{} throws {}", self.fn_info(d).name, self.display(t));
                    crate::units::at::grew(line!(), file!(), &what);
                }
            }
        }
        if grew {
            crate::units::at::grew(line!(), file!(), "");
            self.fn_sites.grew = true;
        }
        grew
    }

    /// Add the members of `t` to the hint of function `d` for the next check; true when new.
    fn add_recursion_hint(&mut self, d: DefId, t: TyId) -> bool {
        let ms: Option<Vec<Portable>> = (self.error_members(t).into_iter())
            .map(|m| self.port(m, 0))
            .collect();
        let Some(ms) = ms else {
            return false;
        };
        let span = self.def_spans[d.0 as usize];
        let mut all = match self.fn_sites.found.hints.get(&d) {
            Some((s, old)) if *s == span => old.clone(),
            _ => vec![],
        };
        let before = all.len();
        for m in ms {
            if !all.contains(&m) {
                all.push(m);
            }
        }
        let new = all.len() > before;
        self.fn_sites.found.hints.insert(d, (span, all));
        new
    }

    /// `errors` as what function `d`, or a call through slot `slot` of interface `d`, throws until
    /// a check has inferred it (`std_known`): a hint an earlier check left stands.
    pub(crate) fn first_guess(&mut self, d: DefId, slot: Option<u32>, errors: &[DefId]) {
        if errors.is_empty() {
            return;
        }
        let ms = (errors.iter())
            .map(|e| Portable::Def(*e, self.def_spans[e.0 as usize], vec![]))
            .collect();
        let hint = (self.def_spans[d.0 as usize], ms);
        let seeds = &mut self.fn_sites.seeds;
        match slot {
            Some(slot) => _ = seeds.slots.entry((d, slot)).or_insert(hint),
            None => _ = seeds.hints.entry(d).or_insert(hint),
        }
    }

    /// What the previous check inferred function `d` throws (see [`FnTypeSeeds::hints`]).
    pub(crate) fn recursion_hint(&mut self, d: DefId) -> Option<TyId> {
        let (span, ms) = self.fn_sites.seeds.hints.get(&d)?.clone();
        if self.def_spans.get(d.0 as usize) != Some(&span) {
            return None;
        }
        let ms: Vec<TyId> = ms.iter().filter_map(|p| self.unport(p)).collect();
        self.error_union(&ms)
    }

    /// Keep `t`, what slot `slot` of `iface` throws in the final inference, for the next check
    /// (see [`FnTypeSeeds::slots`]); true when the program is checked again for it.
    pub(crate) fn record_slot_hint(&mut self, iface: DefId, slot: u32, t: TyId) -> bool {
        let part = self.part_shown(iface);
        if self.fn_sites.last || !(self.collected(iface) || part.is_some()) {
            return false;
        }
        let ms: Option<Vec<Portable>> = (self.error_members(t).into_iter())
            .map(|m| self.port(m, 0))
            .collect();
        let Some(ms) = ms else {
            return false;
        };
        let span = self.def_spans[iface.0 as usize];
        let found = &self.fn_sites.found;
        let mut all = match &part {
            Some(p) => found.part_slots.get(&(p.clone(), slot)).cloned(),
            None => (found.slots.get(&(iface, slot)))
                .filter(|(s, _)| *s == span)
                .map(|(_, old)| old.clone()),
        }
        .unwrap_or_default();
        let before = all.len();
        for m in ms {
            if !all.contains(&m) {
                all.push(m);
            }
        }
        if all.len() == before {
            return false;
        }
        let found = &mut self.fn_sites.found;
        match part {
            Some(p) => _ = found.part_slots.insert((p, slot), all),
            None => _ = found.slots.insert((iface, slot), (span, all)),
        }
        crate::units::at::grew(line!(), file!(), "");
        self.fn_sites.grew = true;
        true
    }

    /// An intersection's object part as written, for the interface made of it.
    fn part_shown(&self, iface: DefId) -> Option<String> {
        let made = self.part_ifaces.holds(iface);
        self.iface(iface).filter(|_| made).map(|i| i.name.clone())
    }

    /// What the previous check inferred a call through slot `slot` of `iface` throws (see
    /// [`FnTypeSeeds::slots`]).
    pub(crate) fn slot_hint(&mut self, iface: DefId, slot: u32) -> Option<TyId> {
        let ms = match self.part_shown(iface) {
            Some(p) => self.fn_sites.seeds.part_slots.get(&(p, slot))?.clone(),
            None => {
                let (span, ms) = self.fn_sites.seeds.slots.get(&(iface, slot))?.clone();
                if self.def_spans.get(iface.0 as usize) != Some(&span) {
                    return None;
                }
                ms
            }
        };
        let ms: Vec<TyId> = ms.iter().filter_map(|p| self.unport(p)).collect();
        self.error_union(&ms)
    }
}
