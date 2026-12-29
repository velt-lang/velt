//! The rounds of a check: the sites a check starts with and what it finds for the next one, and
//! the sites of a check by units from one round of the app's stage to the next.

use super::*;

impl FnSites {
    /// These sites for another round of a check by units (`crate::units`), which starts from
    /// std's frozen unit: what std's check recorded (where types are written, std's sites and
    /// flows) stays; what depends on the round's sets starts as [`Self::new`] starts it.
    pub fn reseed(&mut self, seeds: FnTypeSeeds, last: bool) {
        let fresh = FnSites::new(seeds, last);
        self.use_vars = fresh.use_vars;
        self.user_vars = fresh.user_vars;
        self.found = fresh.found;
        self.seeds = fresh.seeds;
        self.last = last;
        self.grew = false;
        self.sites_grew = false;
        // Whether the calls through `any` throw is asked of this round's seeds and program: std's
        // answer, as it was checked alone, had the types of fields found again in every round.
        self.any_now = AnyNow::default();
        self.quiet.clear();
        self.target_defs.clear();
        // What this round refuses (`FnCx::proxy_fn_refused`) is this round's.
        self.proxy_refused.clear();
        self.proxy_refused_unknown = false;
        self.indirect.clear();
        self.indirect_sites.clear();
        // What the variables solved to is this round's: a type solved in an earlier round (a
        // union of trap variables, `never` while the traps' sets were empty) is solved again
        // from this round's sets.
        self.solved.clear();
        self.sets_empty = None;
    }
}

impl FnTypeSeeds {
    /// What of these a body is checked otherwise for, wherever it is written, the first there is:
    /// as [`crate::body::lazy_std::Assumed::changes_bodies`], with every field sorted.
    pub(crate) fn changes_bodies(&self) -> Option<&'static str> {
        let FnTypeSeeds {
            methods,
            any_calls_throw,
            wrappers,
            any_loose,
            any_generators,
            any_rejects,
            held_in,
            // What is stored into the types a package wrote is asked as it is stored
            // (`Ctx::note_package_site`, which a check with these sets has met).
            sites: _,
            closure_targets: _,
            // The errors of recursive calls, of the program's interfaces and of std's functions
            // (`crate::units::raised`, `crate::units::glue`).
            hints: _,
            slots: _,
            part_slots: _,
            std_catches: _,
            // Of the unit's own check: a finished one has none.
            open_catches: _,
            // How the sets are found.
            no_vars: _,
            exact: _,
            no_early: _,
            early_lasts: _,
            any_loose_off: _,
            wrappers_off: _,
            any_calls_off: _,
            any_calls_off_in: _,
            any_calls_only: _,
            any_calls_from: _,
            any_calls_tried: _,
            origins: _,
            base_reported: _,
            program_from: _,
            // Of a program with proxies, which has none of its packages in the unit.
            proxy_sites: _,
            proxy_fields_off: _,
            proxy_fields_off_in: _,
            // By where the program wrote it.
            tdz_stops: _,
        } = self;
        // By rule in every check, the unit's as well ([`Self::any_by_rule`]).
        let found = |is: &bool| *is && !super::super::common::common().anycalls;
        let all = [
            (
                found(any_calls_throw),
                "makes an `any` of a function that throws",
            ),
            (found(any_generators), "makes an `any` of a generator"),
            (
                found(any_rejects),
                "makes an `any` of a promise that rejects",
            ),
            (*any_loose, "stores an `any`'s errors by their type"),
            (!methods.is_empty(), "writes an interface's method"),
            (!wrappers.is_empty(), "wraps a function"),
            (
                !held_in.is_empty(),
                "takes a promise out of a type parameter",
            ),
        ];
        all.iter().find(|(is, _)| *is).map(|(_, what)| *what)
    }

    /// The seeds of a check that starts over without `any_calls_throw`
    /// (`Ctx::without_any_calls`), keeping where `now` (the current seeds) turns a typed proxy's
    /// field errors off. `from`: where this check reported errors and what it refused
    /// (`any_calls_from`), when one with the calls off in some functions may come after it.
    pub(in crate::throws) fn without_any_calls(
        now: &FnTypeSeeds,
        from: Option<(Vec<Span>, FxHashSet<Span>)>,
    ) -> Self {
        FnTypeSeeds {
            any_calls_off: true,
            any_calls_from: from,
            any_calls_off_in: Default::default(),
            ..Self::kept_of(now)
        }
    }

    /// The seeds of a check that starts over with the calls of `off` giving a wrapper back without
    /// its errors (`Ctx::without_wrappers`).
    pub(in crate::throws) fn with_wrappers_off(now: &FnTypeSeeds, off: FxHashSet<Span>) -> Self {
        FnTypeSeeds {
            wrappers_off: off,
            ..Self::kept_of(now)
        }
    }

    /// The seeds of a check in which calls through `any` throw it by rule (`throws::common`), and
    /// what a program holds as `any` may reject or be a generator: nothing about it is found late.
    pub(crate) fn any_by_rule() -> Self {
        FnTypeSeeds {
            any_calls_throw: true,
            any_rejects: true,
            any_generators: true,
            // With one error type there is nothing to find for a function type.
            no_vars: super::super::common::common().types,
            exact: super::super::common::common().types,
            ..Default::default()
        }
    }

    /// The seeds of a check in which everything a check with errors is started over without is
    /// off (`crate::rounds`).
    pub(crate) fn all_off() -> Self {
        FnTypeSeeds {
            any_calls_off: true,
            any_loose_off: true,
            proxy_fields_off: true,
            ..Default::default()
        }
    }

    /// Do calls through `any` throw nothing anywhere?
    pub(crate) fn any_calls_off_everywhere(&self) -> bool {
        self.any_calls_off
    }

    /// These seeds of a check from the start, with the sets of `sets`: those of the last round of
    /// a check in which calls through `any` threw nothing anywhere. They are part of what this
    /// one finds, where some throw, and all of it where none does: sets only grow with what
    /// throws. Only when the two turn the same errors of proxies off.
    pub(crate) fn with_settled(&self, sets: &Self) -> Self {
        let same = self.any_loose_off == sets.any_loose_off
            && self.proxy_fields_off == sets.proxy_fields_off
            && self.proxy_fields_off_in == sets.proxy_fields_off_in;
        if !same {
            return self.clone();
        }
        FnTypeSeeds {
            any_calls_off: self.any_calls_off,
            any_calls_from: self.any_calls_from.clone(),
            any_calls_off_in: self.any_calls_off_in.clone(),
            any_calls_only: self.any_calls_only.clone(),
            any_calls_tried: self.any_calls_tried,
            wrappers: &self.wrappers | &sets.wrappers,
            wrappers_off: self.wrappers_off.clone(),
            ..sets.clone()
        }
    }

    /// The seeds of a check that starts over without what sites took by their type alone.
    pub(in crate::throws) fn without_any_loose(now: &FnTypeSeeds) -> Self {
        FnTypeSeeds {
            any_loose_off: true,
            ..Self::kept_of(now)
        }
    }

    /// The seeds of a check that starts over with the calls through `any` throwing nothing in
    /// `off_in` only (`throws::any_call_fns`).
    pub(in crate::throws) fn any_calls_off_in(
        now: &FnTypeSeeds,
        off_in: FxHashSet<Span>,
        only: FxHashSet<Span>,
    ) -> Self {
        FnTypeSeeds {
            any_calls_off_in: off_in,
            any_calls_only: only,
            any_calls_tried: now.any_calls_tried + 1,
            ..Self::kept_of(now)
        }
    }

    /// The seeds of a check that starts over finding the flag of calls through `any` after
    /// inference only (`any_calls::note`): what the checks so far found may rest on the types
    /// committed with it while bodies were checked. Keeps where `now` turns a typed proxy's
    /// field errors off.
    pub(in crate::throws) fn without_early(now: &FnTypeSeeds) -> Self {
        FnTypeSeeds {
            no_early: true,
            ..Self::kept_of(now)
        }
    }

    /// The seeds of a check that starts over with a typed proxy's field reads throwing nothing
    /// in the functions of `off_in` (by declaration span), or anywhere when `off_in` is `None`
    /// (`Ctx::without_proxy_fields`), keeping `any_calls_off`.
    pub(in crate::throws) fn without_proxy_fields(
        now: &FnTypeSeeds,
        off_in: Option<FxHashSet<Span>>,
    ) -> Self {
        let mut s = Self::kept_of(now);
        s.any_calls_off = now.any_calls_off;
        s.any_calls_from = now.any_calls_from.clone();
        match off_in {
            Some(fns) => s.proxy_fields_off_in = fns,
            None => s.proxy_fields_off = true,
        }
        s
    }

    /// Fresh seeds that keep only where `now` turns the errors of a typed proxy's fields and of
    /// calls through `any` off, which functions give back a wrapper, and that the flag of calls
    /// through `any` is found after inference only, where the reason for that stays: a check that
    /// starts over and found it early again would be made for nothing once more.
    fn kept_of(now: &FnTypeSeeds) -> Self {
        FnTypeSeeds {
            wrappers: now.wrappers.clone(),
            wrappers_off: now.wrappers_off.clone(),
            any_loose_off: now.any_loose_off,
            no_early: now.no_early && now.early_lasts,
            early_lasts: now.early_lasts,
            held_in: now.held_in.clone(),
            proxy_fields_off: now.proxy_fields_off,
            proxy_fields_off_in: now.proxy_fields_off_in.clone(),
            any_calls_off_in: now.any_calls_off_in.clone(),
            any_calls_only: now.any_calls_only.clone(),
            any_calls_tried: now.any_calls_tried,
            ..Default::default()
        }
    }
}

impl FnSites {
    /// The sites of a check with `seeds`; `last`: the program is not checked again whatever
    /// this check finds.
    pub fn new(seeds: FnTypeSeeds, last: bool) -> Self {
        let allowed = std::env::var_os("VELT_NO_SITE_VARS").is_none_or(|v| v.is_empty());
        let c = crate::throws::common::common();
        let user_vars = seeds.sites.is_empty()
            && !seeds.no_vars
            && allowed
            && (c.nonparam || !(c.fns || c.promises));
        let trap_vars = allowed && !seeds.exact && !seeds.proxy_sites.is_empty();
        let mut found = seeds.clone();
        found.origins.for_new_check();
        FnSites {
            use_vars: user_vars || trap_vars,
            user_vars,
            found,
            seeds,
            last,
            ..Default::default()
        }
    }

    /// Did a site of the program get a variable? In a check that could make them and met none, what
    /// the promises of async calls bring is found as in one without variables.
    pub(in crate::throws) fn program_has_vars(&self) -> bool {
        self.user_vars && !self.vars.is_empty()
    }

    /// The sets to check the program with again, when this check added to them.
    pub fn grown(&self) -> Option<FnTypeSeeds> {
        let mut seeds = match self.grew {
            _ if !self.again() => return None,
            true => self.found.clone(),
            // A unit's next check knows only this more: what else this one found it would keep, and each
            // program read it.
            false => self.seeds.clone(),
        };
        seeds.open_catches.extend(&self.open);
        // Reads of more late `const`s stop now: what the sets took from their `ReferenceError`
        // goes, and the next check infers them again (`throws::tdz_stops`).
        if let Some(re) = self.tdz_strip {
            let keep = |p: &Portable| !matches!(p, Portable::Def(d, ..) if *d == re);
            let sets = (seeds.sites.values_mut())
                .chain(seeds.hints.values_mut().map(|h| &mut h.1))
                .chain(seeds.slots.values_mut().map(|h| &mut h.1))
                .chain(seeds.part_slots.values_mut());
            for set in sets {
                set.retain(keep);
            }
        }
        Some(seeds)
    }

    /// The variables could not express what this check found: check again with their solved
    /// sets written in (`throws::vars`). A check without the program's own variables has only
    /// std/proxy's trap variables (`new`), which a check with `no_vars` keeps: the next one has
    /// none, or it would be this check again, with the same sets, until the last round (#3041).
    pub(in crate::throws) fn fallback(&mut self) {
        if !self.user_vars {
            self.found.exact = true;
        }
        self.found.no_vars = true;
        self.grew = true;
        let quiet = std::mem::take(&mut self.quiet);
        merge_seeds(&mut self.found, quiet, &self.flows);
    }

    /// The check with error-set variables reported errors (`reported`): the sets to check the
    /// program with again without variables (as written, the sets found by checking again),
    /// whose diagnostics are the program's (`throws::vars`). Only while some set is not empty
    /// and the program is not checked again anyway ([`Ctx::checked_again`]).
    pub(super) fn doubted(&self, reported: bool) -> Option<FnTypeSeeds> {
        (reported && self.shows_vars()).then(|| {
            let mut s = self.found.clone();
            merge_seeds(&mut s, self.quiet.clone(), &self.flows);
            s.no_vars = true;
            s.exact = true;
            s
        })
    }

    /// Does a diagnostic of this check show a variable as nothing where a check without
    /// variables shows its set: has it variables (a check without any shows none), a set that
    /// is not empty (or not solved), and is it not checked again anyway with the sets it found
    /// (without the program's variables)?
    pub(super) fn shows_vars(&self) -> bool {
        let none = self.vars.is_empty() || self.sets_empty == Some(true);
        self.use_vars && !none && !self.again()
    }

    /// Did this check count a typed proxy's field reads as throwing
    /// (`Ctx::without_proxy_fields`)?
    pub(crate) fn proxy_fields_on(&self) -> bool {
        self.proxy_fields && !self.seeds.proxy_fields_off
    }

    /// Does this check count errors of proxies' fields or views, which one with errors is started
    /// over without (`Ctx::without_proxy_fields`)? With one error type none is.
    pub(crate) fn counts_proxy_fields(&self) -> bool {
        !super::super::common::common().types
            && (self.proxy_fields || self.view_refusals)
            && !self.seeds.proxy_fields_off
    }

    /// Is this the last check, whatever it finds?
    pub fn is_last(&self) -> bool {
        self.last
    }

    /// Will the program be checked again (the passes after throws inference can be skipped)?
    pub fn again(&self) -> bool {
        (self.grew || !self.open.is_empty()) && !self.last
    }
}

/// Add the sets `more` to `seeds`, and to the sites their values flow to (as
/// `Ctx::add_to_site` does).
fn merge_seeds(
    seeds: &mut FnTypeSeeds,
    more: FxHashMap<Span, Vec<Portable>>,
    flows: &FxHashMap<Span, Vec<Span>>,
) {
    let mut more: Vec<(Span, Vec<Portable>)> = more.into_iter().collect();
    more.sort_by_key(|(s, _)| (s.file, s.lo, s.hi));
    for (s, ms) in more {
        let mut work = vec![s];
        while let Some(s) = work.pop() {
            let set = seeds.sites.entry(s).or_default();
            let mut grew = false;
            for m in &ms {
                if !set.contains(m) {
                    set.push(m.clone());
                    grew = true;
                }
            }
            if grew {
                work.extend(flows.get(&s).into_iter().flatten().copied());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::FileId;

    /// Seeds of a program that met one std/proxy trap site.
    fn with_trap() -> FnTypeSeeds {
        let mut s = FnTypeSeeds::default();
        s.proxy_sites.insert(Span::new(FileId(0), 10, 20));
        s
    }

    /// A check falling back from the program's own variables keeps the trap variables, as
    /// before: only the program's are written in.
    #[test]
    fn fallback_from_program_vars_keeps_trap_vars() {
        let mut sites = FnSites::new(with_trap(), false);
        assert!(sites.user_vars);
        sites.fallback();
        let next = FnSites::new(sites.grown().expect("checked again"), false);
        assert!(!next.user_vars);
        assert!(next.use_vars, "the trap variables stay");
    }

    /// A check with only trap variables (the program's written in) that falls back again is
    /// checked once more without any variable: not with its own sets, round after round, until
    /// the limit (#3041, sigx's hydration-core).
    #[test]
    fn fallback_with_only_trap_vars_drops_them() {
        let mut sites = FnSites::new(with_trap(), false);
        sites.fallback();
        let mut second = FnSites::new(sites.grown().expect("checked again"), false);
        second.fallback();
        let seeds = second.grown().expect("checked again");
        assert_ne!(seeds, second.seeds, "the next check differs from this one");
        let third = FnSites::new(seeds, false);
        assert!(!third.use_vars, "no variables left");
        // And it doesn't fall back: a check without variables never calls `fallback`.
    }
}
