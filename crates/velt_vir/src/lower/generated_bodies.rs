//! Generated functions (docs/internals/design/source-generators.md): an instance of one is built
//! from the definition a source generator wrote for its type arguments.

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::record::{self, Say};
use super::work_defs::work_target;
use super::{ice, Cx, Work};

impl Cx<'_> {
    /// `work` for an instance of a generated function built from its generated definition
    /// instead (`hir::Program::generated`; docs/internals/design/source-generators.md).
    pub(super) fn generated_instance(&mut self, mut work: Work) -> Work {
        if self.hir.generated().is_empty() {
            return work;
        }
        if let Some((d, targs)) = work_target(&mut work) {
            if let Some(body) = self.generated_body(*d, targs) {
                *d = body;
                targs.clear();
            } else if self.generated_bodies().keys().any(|(g, _)| g == d) {
                let name = &self.fn_def(*d).name;
                ice(format_args!(
                    "no generated code for an instance of `{name}`"
                ));
            }
        }
        work
    }

    /// The generated definition that stands for generated function `d` at `targs`.
    pub(super) fn generated_body(&mut self, d: DefId, targs: &[TyId]) -> Option<DefId> {
        let body = self.generated_bodies().get(&(d, targs.to_vec())).copied()?;
        // For any other function there is none in any program.
        record::asked("generated_body", || (d, targs).say(), || Some(body).say());
        Some(body)
    }

    /// The code a call of `d` with `targs` runs, for a scan of what it does: of a generated function
    /// the definition generated for the instance, as its own body is empty. `None` where no
    /// definition is found for a generated function's instance: it may do anything.
    pub(super) fn code_of(&mut self, d: DefId, targs: Vec<TyId>) -> Option<(DefId, Vec<TyId>)> {
        if self.hir.generated().is_empty() {
            return Some((d, targs));
        }
        let canon: Vec<TyId> = targs.iter().map(|t| self.canon(*t)).collect();
        if let Some(body) = self.generated_body(d, &canon) {
            return Some((body, vec![]));
        }
        let generated = self.generated_bodies().keys().any(|(g, _)| *g == d);
        (!generated).then_some((d, targs))
    }

    fn generated_bodies(&mut self) -> &FxHashMap<(DefId, Vec<TyId>), DefId> {
        if self.generated_canon.is_none() {
            // Work items carry canonical type arguments (one type per anonymous shape), which
            // the instances' own may not be (a generic object type at its arguments).
            let _table = record::apart();
            let hir = self.hir;
            let entries: Vec<_> = (hir.generated().all())
                .map(|((g, targs), body)| {
                    let targs = targs.iter().map(|t| self.canon(*t)).collect();
                    ((*g, targs), *body)
                })
                .collect();
            self.generated_canon = Some(canonical_generated(entries));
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
