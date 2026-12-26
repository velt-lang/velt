//! What the trace glue looks into in a program with weak maps, for the seed of a build: the
//! environments of the closures made at each function type (`Boxing::env_traced`) and what the
//! frames of its generators hold (`Boxing::gen_types`). Each pass finds both whole, so without them
//! such a program always took a second pass. They are names, as the rest of the seed; one the
//! program doesn't have is left out, and the pass finds what is missing.

use rustc_hash::FxHashMap;
use velt_sema::hir::{Def, DefId, TyId};

use super::names::Names;
use super::Boxing;
use crate::lower::boxing::CycleKey;
use crate::lower::{record, Cx};

/// [`CycleKey`] by names: the types a function type has, or an interface.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum KeyName {
    Fixed(Vec<String>, String, String, bool),
    Generic(String),
}

/// A closure and its type arguments.
type ClosureName = (String, Vec<String>);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TracedSeed {
    /// Per function type, the closures made at it and their type arguments.
    pub envs: Vec<(KeyName, Vec<ClosureName>)>,
    /// Per generator object's class, the types its frames hold.
    pub frames: Vec<(String, Vec<String>)>,
}

impl TracedSeed {
    /// The interfaces it names.
    pub fn generic_ifaces(&self) -> impl Iterator<Item = &String> {
        self.envs.iter().filter_map(|(key, _)| match key {
            KeyName::Generic(name) => Some(name),
            KeyName::Fixed(..) => None,
        })
    }

    /// The types it names.
    pub fn types(&self) -> impl Iterator<Item = &String> {
        let envs = self.envs.iter().flat_map(|(key, closures)| {
            let key = match key {
                KeyName::Fixed(params, ret, throws, _) => {
                    params.iter().chain([ret, throws]).collect()
                }
                KeyName::Generic(_) => vec![],
            };
            key.into_iter()
                .chain(closures.iter().flat_map(|(_, ts)| ts))
        });
        let frames = (self.frames.iter()).flat_map(|(t, holds)| [t].into_iter().chain(holds));
        envs.chain(frames)
    }
}

impl Cx<'_> {
    pub(super) fn traced_seed(&self, b: &Boxing, names: &Names) -> TracedSeed {
        let ty = |t: &TyId| self.seed_type_name(*t, names);
        let tys = |ts: &[TyId]| ts.iter().map(ty).collect::<Vec<_>>();
        let mut envs: Vec<_> = (b.env_traced.whole(record::between()).iter())
            .filter_map(|(key, closures)| {
                let key = match key {
                    CycleKey::Fixed(ps, r, t, rest) => KeyName::Fixed(tys(ps), ty(r), ty(t), *rest),
                    CycleKey::Generic(d) => KeyName::Generic(self.seed_def_name(*d, names)?),
                };
                let closures = closures.iter().map(|(d, ts)| (self.def_name(*d), tys(ts)));
                Some((key, closures.collect::<Vec<_>>()))
            })
            .collect();
        envs.sort();
        let frames = b.gen_types.whole(record::between()).iter();
        let mut frames: Vec<_> = frames.map(|(t, holds)| (ty(t), tys(holds))).collect();
        frames.sort();
        TracedSeed { envs, frames }
    }

    /// Puts `seed` into `b`, by the types and definitions of these names.
    pub(super) fn with_traced(
        &self,
        b: &mut Boxing,
        seed: &TracedSeed,
        tys: &FxHashMap<String, Vec<TyId>>,
        defs: &FxHashMap<String, Vec<DefId>>,
    ) {
        // A name that two types have says neither.
        let ty = |n: &String| match tys.get(n).map(Vec::as_slice) {
            Some([t]) => Some(*t),
            _ => None,
        };
        let all = |ns: &[String]| ns.iter().map(ty).collect::<Option<Vec<TyId>>>();
        let mut fns: FxHashMap<String, Option<DefId>> = FxHashMap::default();
        if !seed.envs.is_empty() {
            for (i, d) in self.hir.all_defs(record::between()).iter().enumerate() {
                if let Def::Fn(_) = d {
                    let d = DefId(i as u32);
                    // A name two functions have says neither.
                    let known = fns.entry(self.def_name(d));
                    known.and_modify(|k| *k = None).or_insert(Some(d));
                }
            }
        }
        let envs = seed.envs.iter().filter_map(|(key, closures)| {
            let key = match key {
                KeyName::Fixed(ps, r, t, rest) => CycleKey::Fixed(all(ps)?, ty(r)?, ty(t)?, *rest),
                KeyName::Generic(d) => match defs.get(d)?.as_slice() {
                    [d] => CycleKey::Generic(*d),
                    _ => return None,
                },
            };
            let closures = closures.iter();
            let closures = closures.filter_map(|(d, ts)| Some((fns.get(d).copied()??, all(ts)?)));
            let mut closures: Vec<(DefId, Vec<TyId>)> = closures.collect();
            // As `closures_by_key` has them.
            closures.sort_by_key(|(d, ts)| (d.0, ts.iter().map(|t| t.0).collect::<Vec<_>>()));
            Some((key, closures))
        });
        b.env_traced.set(envs.collect());
        let frames = seed.frames.iter();
        let frames = frames.filter_map(|(t, holds)| Some((ty(t)?, all(holds)?)));
        b.gen_types.set(frames.collect());
        b.weak_envs.set(!seed.envs.is_empty());
    }
}
