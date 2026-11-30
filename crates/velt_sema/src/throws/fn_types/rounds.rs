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
        self.quiet.clear();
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
    /// The seeds of a check that starts over without `any_calls_throw`
    /// (`Ctx::without_any_calls`).
    pub(in crate::throws) fn without_any_calls() -> Self {
        FnTypeSeeds {
            any_calls_off: true,
            ..Default::default()
        }
    }

    /// The seeds of a check that starts over finding the flag of calls through `any` after
    /// inference only (`any_calls::note`): what the checks so far found may rest on the types
    /// committed with it while bodies were checked.
    pub(in crate::throws) fn without_early() -> Self {
        FnTypeSeeds {
            no_early: true,
            ..Default::default()
        }
    }
}

impl FnSites {
    /// The sites of a check with `seeds`; `last`: the program is not checked again whatever
    /// this check finds.
    pub fn new(seeds: FnTypeSeeds, last: bool) -> Self {
        let allowed = std::env::var_os("VELT_NO_SITE_VARS").is_none_or(|v| v.is_empty());
        let user_vars = seeds.sites.is_empty() && !seeds.no_vars && allowed;
        let trap_vars = allowed && !seeds.exact && !seeds.proxy_sites.is_empty();
        FnSites {
            use_vars: user_vars || trap_vars,
            user_vars,
            found: seeds.clone(),
            seeds,
            last,
            ..Default::default()
        }
    }

    /// The sets to check the program with again, when this check added to them.
    pub fn grown(&self) -> Option<FnTypeSeeds> {
        (self.grew && !self.last).then(|| self.found.clone())
    }

    /// The variables could not express what this check found: check again with their solved
    /// sets written in (`throws::vars`).
    pub(in crate::throws) fn fallback(&mut self) {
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

    /// Is this the last check, whatever it finds?
    pub fn is_last(&self) -> bool {
        self.last
    }

    /// Will the program be checked again (the passes after throws inference can be skipped)?
    pub fn again(&self) -> bool {
        self.grew && !self.last
    }
}
