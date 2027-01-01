//! Generated functions (docs/internals/design/source-generators.md): an instance of one is built
//! from the definition a source generator wrote for its type arguments.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{DefId, TyId};

use super::record::{self, Say};
use super::work_defs::work_target;
use super::{Cx, Work};
use crate::refusing::refuse;

/// The definitions generated for the instances of generated functions (`hir::Program::generated`).
#[derive(Default)]
pub(super) struct Generated {
    /// By canonical instance ([`canonical_generated`]).
    bodies: FxHashMap<(DefId, Vec<TyId>), DefId>,
    /// The functions with an instance: asked first, of every callee.
    fns: FxHashSet<DefId>,
}

impl Cx<'_> {
    /// `work` for an instance of a generated function built from its generated definition
    /// instead (`hir::Program::generated`; docs/internals/design/source-generators.md).
    pub(super) fn generated_instance(&mut self, mut work: Work) -> Work {
        // Whether it has any at all is no question: an instance of a generated function asks for its
        // own below, and nothing else depends on it.
        if record::table(|o| self.hir.generated().all(o).next().is_none()) {
            return work;
        }
        if let Some((d, targs)) = work_target(&mut work) {
            if let Some(body) = self.generated_body(*d, targs) {
                *d = body;
                targs.clear();
            } else if self.generated().fns.contains(d) {
                let name = &self.fn_def(*d).name;
                // One only a dynamic value may reach by name, of a type a generator might refuse, was not
                // asked for (velt_sema `generated::demand`): its own body stops the program if it runs.
                refuse(format_args!(
                    "no generated code for an instance of `{name}`"
                ));
            }
        }
        work
    }

    /// The generated definition that stands for generated function `d` at `targs`.
    pub(super) fn generated_body(&mut self, d: DefId, targs: &[TyId]) -> Option<DefId> {
        let of = self.generated();
        if !of.fns.contains(&d) {
            return None;
        }
        let body = of.bodies.get(&(d, targs.to_vec())).copied()?;
        // For any other function there is none in any program.
        record::asked("generated_body", || (d, targs).say(), || Some(body).say());
        Some(body)
    }

    /// The code a call of `d` with `targs` runs, for a scan of what it does: of a generated function
    /// the definition generated for the instance, as its own body is empty. `None` where no
    /// definition is found for a generated function's instance: it may do anything. Sema generates
    /// one for every instance the program's code calls, so a function with none at all is called by
    /// no code that runs.
    pub(super) fn code_of(&mut self, d: DefId, targs: Vec<TyId>) -> Option<(DefId, Vec<TyId>)> {
        if !self.generated().fns.contains(&d) {
            return Some((d, targs));
        }
        let canon: Vec<TyId> = targs.iter().map(|t| self.canon(*t)).collect();
        self.generated_body(d, &canon).map(|body| (body, vec![]))
    }

    /// Has `d` generated bodies, for some instance?
    pub(super) fn is_generated(&mut self, d: DefId) -> bool {
        !self.hir.generated().is_empty() && self.generated().fns.contains(&d)
    }

    fn generated(&mut self) -> &Generated {
        if self.generated_canon.is_none() {
            // Work items carry canonical type arguments (one type per anonymous shape), which
            // the instances' own may not be (a generic object type at its arguments).
            let hir = self.hir;
            let entries: Vec<_> = record::table(|o| {
                let mut all: Vec<_> = hir.generated().all(o).collect();
                all.sort_unstable_by_key(|(_, body)| body.0);
                (all.into_iter())
                    .map(|((g, targs), body)| {
                        let targs = targs.iter().map(|t| self.canon(*t)).collect();
                        ((*g, targs), *body)
                    })
                    .collect()
            });
            self.generated_canon = Some(Generated {
                fns: entries.iter().map(|((g, _), _)| *g).collect(),
                bodies: canonical_generated(entries),
            });
        }
        self.generated_canon.get_or_insert_default()
    }
}

/// The generated definitions by canonical instance (`hir::Program::generated` with canonical
/// type arguments). Two instances can have one canonical form, such as two unions that erase to
/// one layout, and their generated bodies are then the same code; which one is used must not
/// depend on the map's iteration order (#2243: it changed from run to run), so the smallest
/// `DefId` wins.
fn canonical_generated(
    entries: impl IntoIterator<Item = ((DefId, Vec<TyId>), DefId)>,
) -> FxHashMap<(DefId, Vec<TyId>), DefId> {
    let mut map: FxHashMap<(DefId, Vec<TyId>), DefId> = FxHashMap::default();
    for (key, body) in entries {
        let kept = map.entry(key).or_insert(body);
        *kept = (*kept).min(body);
    }
    map
}

#[cfg(test)]
mod canonical_generated_tests {
    use super::*;

    /// Two instances with one canonical form: whatever order they come in, the same body.
    #[test]
    fn the_same_body_whatever_the_order() {
        let key = (DefId(7), vec![TyId(3)]);
        let a = ((key.clone(), DefId(20)), (key.clone(), DefId(12)));
        let other = ((DefId(7), vec![TyId(4)]), DefId(30));
        let forward = canonical_generated([a.0.clone(), a.1.clone(), other.clone()]);
        let backward = canonical_generated([other, a.1, a.0]);
        assert_eq!(forward, backward);
        assert_eq!(forward[&key], DefId(12));
    }
}
