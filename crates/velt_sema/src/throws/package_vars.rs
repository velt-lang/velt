//! The error-set variables of packages in std's unit: a program that stores more into one than the
//! unit knew has its packages checked with it (`Ctx::note_package_site`).

use crate::ctx::Ctx;
use crate::hir::TyId;

impl Ctx<'_> {
    /// Before the program is checked over a unit with packages in it: how much each variable's set
    /// has from them, which [`Self::solve_err_vars`] compares.
    pub(crate) fn note_package_vars(&mut self) {
        let (reps, sets) = self.err_var_sets();
        self.package_var_sets = reps.iter().map(|&r| sets[r as usize].len()).collect();
    }

    /// Notes each function type of a package that the program stores more into than its unit knew.
    /// `reps`, `sets`: [`Self::err_var_sets`].
    pub(super) fn compare_package_vars(&mut self, reps: &[u32], sets: &[Vec<TyId>]) {
        for (v, &known) in std::mem::take(&mut self.package_var_sets)
            .iter()
            .enumerate()
        {
            if sets[reps[v] as usize].len() > known {
                self.note_package_site(self.fn_sites.vars[v]);
            }
        }
    }
}
