//! Whether dropping an object the cycle collector tracks may run code of the program: a flag of its
//! descriptor (std's `D_RUNS`), for the searches under a lock, which run none
//! (docs/internals/design/cycles.md). Asked when every function is built, as what function
//! values, interface values and dynamic values hold is known then. An answer that is wrong costs no
//! memory safety: std's `cycleHold`, around every such code, takes it for a callback that may reach
//! objects outside the lock.

use rustc_hash::FxHashSet;

use velt_common::std_modules::CANONICAL_PREFIX;
use velt_sema::hir::{Def, DefId, TyId, TyKind};

use crate::lower::Cx;

/// What [`Cx::drops_run_code`] asks of the program once.
struct Asked {
    /// Types found to run none.
    clean: FxHashSet<TyId>,
    /// Has the program a type with a dispose, or a generator, whose `finally` its drop runs?
    any: bool,
}

impl Cx<'_> {
    /// Those of the types `of` whose drop may run code the program wrote.
    pub(in crate::lower) fn drops_run_code(&mut self, of: &[TyId]) -> FxHashSet<TyId> {
        let o = crate::lower::record::between();
        let defs = (0..self.hir.all_defs(o).len()).map(|i| DefId(i as u32));
        let any = defs.into_iter().any(|d| match self.hir.def(d) {
            Def::Adt(_) => self.own_dispose(d),
            Def::Fn(f) => f.is_generator && !f.name.starts_with(CANONICAL_PREFIX),
            _ => false,
        });
        let mut asked = Asked {
            clean: FxHashSet::default(),
            any,
        };
        (of.iter().copied())
            .filter(|&t| self.drop_runs_code(t, &mut asked))
            .collect()
    }

    /// Has the type `d` declares a dispose the program wrote? What one of std's runs besides std's
    /// own code is in what the object holds: a function, or a value of a type asked itself.
    fn own_dispose(&self, d: DefId) -> bool {
        let Some(f) = self.dispose_of(d) else {
            return false;
        };
        match self.hir.def(f) {
            Def::Fn(f) => !f.name.starts_with(CANONICAL_PREFIX),
            _ => true,
        }
    }

    fn drop_runs_code(&mut self, t: TyId, asked: &mut Asked) -> bool {
        let mut seen = FxHashSet::default();
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            if asked.clean.contains(&t) || !seen.insert(t) {
                continue;
            }
            if self.mentions_ph(t) {
                return true;
            }
            match self.kind(t) {
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => work.push(e),
                TyKind::Map(k, v) => work.extend([k, v]),
                TyKind::Tuple(_) | TyKind::Result(..) => work.extend(self.part_types(t)),
                TyKind::Adt(d, args) if !self.no_cause(d) => {
                    if self.own_dispose(d) || self.is_generator_obj(t) {
                        return true;
                    }
                    work.extend(args);
                    work.extend(self.part_types(t));
                    if self.is_class(t) {
                        work.extend(self.adt_field_tys(t));
                        if !self.traceable(t) {
                            work.extend(self.hierarchy_classes(None, t));
                        }
                    }
                }
                TyKind::FnPtr { .. } => {
                    let key = self.cycle_key(t);
                    let envs: Vec<(DefId, Vec<TyId>)> = (self.facts.closure_envs.iter())
                        .filter(|(k, ..)| key.is_none() || k.is_none() || *k == key)
                        .map(|(_, d, targs)| (*d, targs.clone()))
                        .collect();
                    for (d, targs) in envs {
                        work.extend(self.env_owned(d, &targs).into_iter().map(|(t, _)| t));
                    }
                }
                TyKind::Dyn(..) if self.is_dynamic(t) => {
                    work.extend(self.facts.dyn_held.iter().copied());
                }
                TyKind::Dyn(i, _) => {
                    let tables = self.facts.iface_impls.iter();
                    work.extend(tables.filter(|(d, ..)| *d == i).map(|&(_, _, t)| t));
                }
                // Its frame may hold anything.
                TyKind::Promise(..) if asked.any => return true,
                TyKind::Promise(t, e) => work.extend([t, e]),
                TyKind::Closure(_) | TyKind::Op(..) | TyKind::Param(_) => return true,
                _ => {}
            }
        }
        asked.clean.extend(seen);
        false
    }
}
