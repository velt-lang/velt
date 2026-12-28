//! Which modules of a check go into std's unit, and in which order ([`Order`]).

use super::at;
use crate::ctx::Ctx;

/// The modules of a check by units in the order its contexts hold them (`VELT_UNITS=2`): std's
/// first, which std's unit is checked over alone, then the app's, added to a copy of std's frozen
/// unit. A module of generated code is the app's (`generating::install` adds none to std's
/// unit), also one generated for a std module's declarations (`<generated>/std/…`, which the
/// driver hands in when an earlier build made it): which ones a check gets, and what is in them,
/// depends on the program and on what was built before. A unit over std's own modules alone
/// depends on neither, so a later step can keep it for another program.
pub(crate) struct Order {
    std: Vec<usize>,
    app: Vec<usize>,
    root: usize,
}

impl Order {
    /// The order of `modules` (a load's, the root at `root`). std's modules are put in the order
    /// of their paths, not the load's: the load meets them in the order the program's imports
    /// (and what std's own code pulls in for them, `JSON.parse<T>`'s modules) lead to, and std's
    /// unit numbers its definitions and types in its modules' order, so std's unit on disk
    /// (`disk`) would depend on the program that saved it (#3907).
    pub(crate) fn of(modules: &[crate::SourceModule], root: usize) -> Order {
        let first = at::first_unit(modules);
        let (mut std, app): (Vec<usize>, Vec<usize>) = (0..modules.len()).partition(|&m| first[m]);
        std.sort_by(|&a, &b| {
            let key = |m: usize| (!modules[m].is_std, &modules[m].path);
            key(a).cmp(&key(b))
        });
        Order { std, app, root }
    }

    /// This order, for the packages alone, over std's finished unit: theirs as a program's modules. None is the
    /// root, which stays one of std's, as in a unit made whole.
    pub(crate) fn over_std(self, modules: &[crate::SourceModule]) -> Order {
        let (std, app): (Vec<usize>, Vec<usize>) =
            self.std.iter().partition(|&&m| modules[m].is_std);
        let root = std[0];
        Order { std, app, root }
    }

    /// Are packages of the program in the unit with std (`at::first_unit`)?
    pub(crate) fn has_packages(&self, modules: &[crate::SourceModule]) -> bool {
        self.std.iter().any(|&m| !modules[m].is_std)
    }

    /// std's modules, which std's unit is checked over.
    pub(crate) fn std_modules<'m>(
        &self,
        modules: &'m [crate::SourceModule],
    ) -> Vec<&'m crate::SourceModule> {
        self.std.iter().map(|&m| &modules[m]).collect()
    }

    /// Add the app's modules to `cx`, a copy of std's unit; the load's root becomes its root.
    pub(crate) fn add_app<'m>(&self, cx: &mut Ctx<'m>, modules: &'m [crate::SourceModule]) {
        let base = cx.modules.len();
        cx.app_modules = base;
        for &m in &self.app {
            let module = &modules[m];
            cx.modules.push(module);
            cx.scopes.push(crate::ctx::ModuleScope {
                is_std: module.is_std,
                is_library: module.is_std || module.is_dependency(),
                ..Default::default()
            });
            cx.lazy.add_module();
        }
        // Resolved over this load's modules; a std module's specifiers this load did not resolve
        // (a stub has no imports of its own, `units::disk`) keep the targets std's unit had.
        let std_targets = std::mem::take(&mut cx.import_targets);
        cx.import_targets = crate::collect::exports::import_targets(&cx.modules);
        for (m, t) in std_targets.into_iter().enumerate().take(base) {
            for (spec, target) in t {
                cx.import_targets[m].entry(spec).or_insert(target);
            }
        }
        if let Some(k) = self.app.iter().position(|&m| m == self.root) {
            cx.root = base + k;
        }
    }

    /// With std's modules in the order std's unit has them: `at[k]` is where (among this
    /// order's std modules) the unit's module `k` is (`disk::load`).
    pub(crate) fn reorder_std(self, at: &[usize]) -> Order {
        let std = at.iter().map(|&k| self.std[k]).collect();
        Order { std, ..self }
    }

    /// Where the load's module `m` is in std's unit (`None`: an app module).
    pub(crate) fn in_std(&self, m: usize) -> Option<usize> {
        self.std.iter().position(|&s| s == m)
    }

    /// Where the load's module `m` is once the app's modules were added at `base`.
    pub(crate) fn in_app(&self, m: usize, base: usize) -> Option<usize> {
        self.in_std(m)
            .or_else(|| self.app.iter().position(|&a| a == m).map(|k| base + k))
    }

    /// Where the app's modules start in `cx` (after std's and the generated ones).
    pub(crate) fn app_base(&self, cx: &Ctx) -> usize {
        cx.modules.len() - self.app.len()
    }
}
