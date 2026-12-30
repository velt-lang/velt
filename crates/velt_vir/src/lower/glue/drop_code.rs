//! Whether dropping an object the cycle collector tracks may run code of the program: a flag of its
//! descriptor (std's `D_RUNS`), for the searches under a lock, which run none
//! (docs/internals/design/cycles.md). Asked when every function is built, as what function
//! values, interface values and dynamic values hold is known then. An answer that is wrong costs no
//! memory safety: std's `cycleHold`, around every such code, takes it for a callback that may reach
//! objects outside the lock.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::std_modules::CANONICAL_PREFIX;
use velt_sema::hir::{Def, DefId, TyId, TyKind};

use crate::lower::boxing::CycleKey;
use crate::lower::Cx;

/// Those of `of` from which something that `held` answers with `None` is reached, by what it says each
/// holds. Each is asked once, and the answer goes back to its holders: a search from each of `of` would go
/// the same ways again for every one that reaches such a thing, and a circle is no end of it.
fn reaching<T: Copy + Eq + std::hash::Hash>(
    of: &[T],
    mut held: impl FnMut(T) -> Option<Vec<T>>,
) -> FxHashSet<T> {
    let mut holders: FxHashMap<T, Vec<T>> = FxHashMap::default();
    let mut found: Vec<T> = vec![];
    let mut seen: FxHashSet<T> = of.iter().copied().collect();
    let mut work: Vec<T> = of.to_vec();
    while let Some(t) = work.pop() {
        let Some(all) = held(t) else {
            // One alone reaches all that is asked.
            if let [one] = of {
                return FxHashSet::from_iter([*one]);
            }
            found.push(t);
            continue;
        };
        for h in all {
            holders.entry(h).or_default().push(t);
            if seen.insert(h) {
                work.push(h);
            }
        }
    }
    let mut reach: FxHashSet<T> = found.iter().copied().collect();
    while let Some(t) = found.pop() {
        for h in holders.remove(&t).unwrap_or_default() {
            if reach.insert(h) {
                found.push(h);
            }
        }
    }
    of.iter().copied().filter(|t| reach.contains(t)).collect()
}

/// What the types that hold the same have in common.
#[derive(PartialEq, Eq, Hash)]
enum Same {
    /// The function types of a key ([`Cx::cycle_key`]): the closures of that key.
    Fn(Option<CycleKey>),
    /// The dynamic types: all that is made dynamic.
    Dynamic,
    /// The types of an interface: what implements it.
    Iface(DefId),
}

/// The first type of each [`Same`]: the others do what it does, and the lists of the program are looked
/// through once for all of them.
type First = FxHashMap<Same, TyId>;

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
        let mut first = First::default();
        reaching(of, |t| self.drop_holds(t, any, &mut first))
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

    /// The types whose values the drop of a `t` drops; `None` where it may run code of the program itself.
    /// `any`: the program has a type with a dispose, or a generator, whose `finally` its drop runs.
    fn drop_holds(&mut self, t: TyId, any: bool, first: &mut First) -> Option<Vec<TyId>> {
        if self.mentions_ph(t) {
            return None;
        }
        let mut held = vec![];
        match self.kind(t) {
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => held.push(e),
            TyKind::Map(k, v) => held.extend([k, v]),
            TyKind::Tuple(_) | TyKind::Result(..) => held.extend(self.part_types(t)),
            TyKind::Adt(d, args) if !self.no_cause(d) => {
                if self.own_dispose(d) || self.is_generator_obj(t) {
                    return None;
                }
                held.extend(args);
                held.extend(self.part_types(t));
                if self.is_class(t) {
                    held.extend(self.adt_field_tys(t));
                    if !self.traceable(t) {
                        held.extend(self.hierarchy_classes(None, t));
                    }
                }
            }
            TyKind::FnPtr { .. } | TyKind::Dyn(..) => {
                let same = match self.kind(t) {
                    TyKind::Dyn(..) if self.is_dynamic(t) => Same::Dynamic,
                    TyKind::Dyn(i, _) => Same::Iface(i),
                    _ => Same::Fn(self.cycle_key(t)),
                };
                match first.get(&same) {
                    Some(&other) => held.push(other),
                    None => {
                        held = self.held_by_all(&same);
                        first.insert(same, t);
                    }
                }
            }
            // Its frame may hold anything.
            TyKind::Promise(..) if any => return None,
            TyKind::Promise(t, e) => held.extend([t, e]),
            TyKind::Closure(_) | TyKind::Op(..) | TyKind::Param(_) => return None,
            _ => {}
        }
        Some(held)
    }

    /// The types that a value of each type of `same` may hold.
    fn held_by_all(&mut self, same: &Same) -> Vec<TyId> {
        let key = match same {
            Same::Fn(key) => key,
            Same::Dynamic => return self.facts.dyn_held.iter().copied().collect(),
            Same::Iface(i) => {
                let tables = self.facts.iface_impls.iter();
                return tables
                    .filter(|(d, ..)| d == i)
                    .map(|&(_, _, t)| t)
                    .collect();
            }
        };
        let envs: Vec<(DefId, Vec<TyId>)> = (self.facts.closure_envs.iter())
            .filter(|(k, ..)| key.is_none() || k.is_none() || k == key)
            .map(|(_, d, targs)| (*d, targs.clone()))
            .collect();
        let mut types = vec![];
        for (d, targs) in envs {
            types.extend(self.env_owned(d, &targs).into_iter().map(|(t, _)| t));
        }
        types.sort_unstable();
        types.dedup();
        types
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything reached from `t`, `t` too.
    fn all_from(t: usize, holds: &[Vec<usize>]) -> FxHashSet<usize> {
        let mut seen = FxHashSet::from_iter([t]);
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            work.extend(holds[t].iter().copied().filter(|&h| seen.insert(h)));
        }
        seen
    }

    /// Graphs with circles, links to oneself and parts nothing reaches: what a search from each says.
    #[test]
    fn what_reaches_code_is_what_a_search_from_each_finds() {
        let mut state = 7u64;
        let mut random = |below: usize| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize % below
        };
        let (mut some, mut none) = (0, 0);
        for round in 0..2000 {
            let n = 1 + random(14);
            let holds: Vec<Vec<usize>> = (0..n)
                .map(|_| (0..random(4)).map(|_| random(n)).collect())
                .collect();
            let runs: Vec<bool> = (0..n).map(|_| random(6) == 0).collect();
            let of: Vec<usize> = match round % 3 {
                0 => vec![random(n)],
                1 => (0..n).filter(|_| random(2) == 0).collect(),
                _ => (0..n).collect(),
            };
            let mut asked = vec![0; n];
            let got = reaching(&of, |t| {
                asked[t] += 1;
                (!runs[t]).then(|| holds[t].clone())
            });
            let leads = |t: usize| all_from(t, &holds).iter().any(|&h| runs[h]);
            let want: FxHashSet<usize> = of.iter().copied().filter(|&t| leads(t)).collect();
            assert_eq!(got, want, "{of:?} {holds:?} {runs:?}");
            assert!(asked.iter().all(|&k| k <= 1), "asked twice: {asked:?}");
            some += want.len();
            none += of.len() - want.len();
        }
        assert!(some > 1000 && none > 1000, "{some} {none}");
    }
}
