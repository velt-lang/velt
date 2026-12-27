//! The closures a function value may hold (`Boxing::env_traced`), in a seed: a program with the
//! cycle collector finds them in its first pass, so each reload took a second one for them.

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::super::cycles_keys::CycleKey;
use super::super::EnvTraced;
use crate::lower::Cx;

/// A closure and the key of the function type it was made at, by name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SeedEnv {
    key: SeedKey,
    /// The closure's function, and its type arguments.
    closure: String,
    targs: Vec<String>,
}

/// A [`CycleKey`] by name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SeedKey {
    Fixed(Vec<String>, String, String, bool),
    Generic(String),
}

impl SeedEnv {
    /// The types it names.
    pub(super) fn types(&self) -> impl Iterator<Item = &String> {
        let (params, more) = match &self.key {
            SeedKey::Fixed(ps, r, t, _) => (&ps[..], vec![r, t]),
            SeedKey::Generic(_) => (&[][..], vec![]),
        };
        params.iter().chain(more).chain(&self.targs)
    }
}

/// The types `envs` has in it.
pub(super) fn env_types(envs: &EnvTraced) -> Vec<TyId> {
    let keys = envs.keys().flat_map(CycleKey::tys);
    let targs = envs.values().flatten().flat_map(|(_, targs)| targs);
    keys.chain(targs.copied()).collect()
}

impl Cx<'_> {
    /// `envs` for the next version of the program, sorted.
    pub(super) fn seed_envs(&self, envs: &EnvTraced) -> Vec<SeedEnv> {
        let name = |t: &TyId| self.type_key(*t);
        let names = |ts: &[TyId]| ts.iter().map(name).collect();
        let mut out: Vec<SeedEnv> = vec![];
        for (key, closures) in envs {
            let key = match key {
                CycleKey::Fixed(ps, r, t, rest) => {
                    SeedKey::Fixed(names(ps), name(r), name(t), *rest)
                }
                CycleKey::Generic(d) => match self.seed_def_name(*d) {
                    Some(d) => SeedKey::Generic(d),
                    None => continue,
                },
            };
            out.extend(closures.iter().filter_map(|(d, targs)| {
                Some(SeedEnv {
                    key: key.clone(),
                    closure: self.seed_def_name(*d)?,
                    targs: names(targs),
                })
            }));
        }
        out.sort();
        out
    }

    /// The closures of `seed` this program has too, as a pass finds them (`closures_by_key`). One
    /// it no longer makes is gone after the first pass, which a second one follows then.
    pub(super) fn envs_of_seed(
        &self,
        seed: &[SeedEnv],
        tys: &FxHashMap<String, Vec<TyId>>,
        defs: &FxHashMap<String, Vec<DefId>>,
    ) -> EnvTraced {
        // None of a name that several have: which one the closure was made at isn't known.
        let ty = |n: &String| match tys.get(n).map(Vec::as_slice) {
            Some(&[t]) => Some(t),
            _ => None,
        };
        let def = |n: &String| match defs.get(n).map(Vec::as_slice) {
            Some(&[d]) => Some(d),
            _ => None,
        };
        let all = |ns: &[String]| ns.iter().map(ty).collect::<Option<Vec<TyId>>>();
        let mut out = EnvTraced::default();
        for e in seed {
            let key = match &e.key {
                SeedKey::Fixed(ps, r, t, rest) => (all(ps).zip(ty(r)).zip(ty(t)))
                    .map(|((ps, r), t)| CycleKey::Fixed(ps, r, t, *rest)),
                SeedKey::Generic(d) => def(d).map(CycleKey::Generic),
            };
            let closure = def(&e.closure).zip(all(&e.targs));
            if let (Some(key), Some(closure)) = (key, closure) {
                out.entry(key).or_default().push(closure);
            }
        }
        for v in out.values_mut() {
            v.sort_by_key(|(d, targs)| (d.0, targs.iter().map(|t| t.0).collect::<Vec<_>>()));
            v.dedup();
        }
        out
    }
}
