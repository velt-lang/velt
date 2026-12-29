//! Generated functions (lower/generated_bodies.rs): each instance is a function of its own, so it has an
//! answer of its own, whoever calls it for whatever types. What a call of one throws by is written as a
//! type here, `Dyn(d, targs)` of the function `d`, which no value has, and which is filled in as a
//! function type is.

use velt_sema::hir::{Def, DefId, Program, TyId, TyKind, TyTable};

use super::types::alike;
use crate::lower::Cx;

/// The generated function and its type arguments that `t` stands for.
pub(super) fn instance<'t>(
    def: impl Fn(DefId) -> &'t Def,
    types: &'t TyTable,
    t: TyId,
) -> Option<(DefId, &'t [TyId])> {
    match types.kind(t) {
        TyKind::Dyn(d, targs) if matches!(def(*d), Def::Fn(_)) => Some((*d, targs)),
        _ => None,
    }
}

/// The definitions generated for the instances of `d` that `d<targs>` may be.
pub(super) fn bodies(p: &Program, types: &TyTable, d: DefId, targs: &[TyId]) -> Vec<DefId> {
    let one = |own: &[TyId]| {
        own.len() == targs.len()
            && (own.iter().zip(targs)).all(|(&a, &b)| alike(p, types, a, b, &mut vec![]))
    };
    (p.generated.iter())
        .filter(|((of, own), _)| *of == d && one(own))
        .map(|(_, &body)| body)
        .collect()
}

impl Cx<'_> {
    /// Does the instance `d<targs>` (canonical) of a generated function throw? `None`: `d` is none.
    pub(super) fn generated_throws(&mut self, d: DefId, targs: &[TyId]) -> Option<bool> {
        if !self.is_generated(d) {
            return None;
        }
        let body = self.generated_body(d, targs);
        Some(body.is_none_or(|b| self.instance_throws(b, &[])))
    }
}
