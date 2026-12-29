//! The promise types that are one type for lowering, whatever they reject with: those of the
//! value types an `any` that may hold a promise that rejects is taken out as
//! (`hir::Program::any_rejecting`, `throws/promise_sites.rs`). `{ p: Promise<string> }` written as
//! a type and the type of the object the `any` holds are then one, and a conversion keeps the
//! object. `readonly::erase` replaces them in the finished program, as it does the types that
//! differ only in `readonly`; lowering does the same for the instances of generic code (velt_vir
//! `promise_payloads.rs`).

use rustc_hash::FxHashMap;

use crate::anon::ShapeField;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, TyId, TyKind};
use crate::readonly::erase_ty;

/// Definitions by the one that replaces them, as `Ctx::readonly_twins`.
type Twins = FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>;

/// How deep object types nest in each other's fields before their promises are taken as they are.
const MAX_ROUNDS: usize = 8;

impl Ctx<'_> {
    /// Are the promises of `value` one type once lowered? `Promise.all` makes one promise of
    /// `T[]` of those of `T`, so an array is as what it holds in the end. All are where one asked
    /// for is of a type parameter (`x as { p: Promise<T> }` in a generic function): what it is
    /// there is known only per call.
    pub(crate) fn one_promise(&self, value: TyId) -> bool {
        let end = self.held_in_the_end(value);
        (self.fn_sites.rejecting.iter())
            .any(|&t| self.held_in_the_end(t) == end || self.mentions_params(t))
    }

    fn held_in_the_end(&self, mut t: TyId) -> TyId {
        while let TyKind::Array(e) = *self.ty.kind(t) {
            t = e;
        }
        t
    }

    /// The widenings of a promise in the body `b` to one that differs in what it rejects with
    /// alone, of a value type whose promises are one type: the promise itself, so that a call
    /// stays a call to what looks for one (`const ps = [f(a), g(b)]`, `body/stored_all.rs`).
    pub(crate) fn drop_same_widenings(&self, b: &mut hir::Block) {
        if self.fn_sites.rejecting.is_empty() {
            return;
        }
        crate::visit::exprs_mut(b, &mut |e| {
            let hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
                args,
            } = &mut e.kind
            else {
                return;
            };
            let [p] = args.as_mut_slice() else { return };
            let value = self.ty.promise_payload(e.ty);
            if value.is_none_or(|v| !self.one_promise(v)) || value != self.ty.promise_payload(p.ty)
            {
                return;
            }
            e.kind = p.kind.clone();
        });
    }

    /// The promise types to replace, each with the one it is, which rejects with `any`.
    fn promises_to_unify(&mut self) -> Vec<(TyId, TyId)> {
        let mut out = vec![];
        let Some(any) = self.any_error() else {
            return out;
        };
        if self.fn_sites.rejecting.is_empty() {
            return out;
        }
        for i in 0..self.ty.table.len() {
            let t = TyId(i as u32);
            if let &TyKind::Promise(v, e) = self.ty.kind(t) {
                // One whose error is a type parameter is matched by it (`extend<V, E> Promise<V, E>`).
                if e != any && self.one_promise(v) && !self.mentions_params(e) {
                    out.push((t, self.ty.promise_rejecting(v, any)));
                }
            }
        }
        out
    }

    /// Puts the promise types to replace into `cache`, once every type has its solved form.
    pub(crate) fn unify_promises(&mut self, twins: &Twins, cache: &mut FxHashMap<TyId, TyId>) {
        for (t, one) in self.promises_to_unify() {
            let one = erase_ty(&mut self.ty, twins, cache, one);
            cache.insert(t, one);
        }
    }

    /// Puts the anonymous object types that have one shape once their promises are one into
    /// `twins`.
    pub(crate) fn unify_promise_objects(&mut self, twins: &mut Twins) {
        let promises = self.promises_to_unify();
        if promises.is_empty() {
            return;
        }
        let shapes = self.promise_shapes();
        let mut ours = Twins::default();
        for _ in 0..MAX_ROUNDS {
            let mut seen: FxHashMap<TyId, TyId> = promises.iter().copied().collect();
            let mut first: FxHashMap<Vec<ShapeField>, DefId> = FxHashMap::default();
            let before = ours.len();
            for (d, fields) in &shapes {
                let shape: Vec<ShapeField> = (fields.iter())
                    .map(|f| ShapeField {
                        ty: erase_ty(&mut self.ty, &ours, &mut seen, f.ty),
                        ..f.clone()
                    })
                    .collect();
                let twin = *first.entry(shape).or_insert(*d);
                if twin != *d {
                    ours.insert(*d, (twin, None));
                }
            }
            if ours.len() == before {
                break;
            }
        }
        // Also as the twin of another (a field-only interface's, a readonly one's).
        for (t, _) in twins.values_mut() {
            if let Some((one, _)) = ours.get(t) {
                *t = *one;
            }
        }
        for (d, twin) in ours {
            twins.entry(d).or_insert(twin);
        }
    }

    /// The program's anonymous object types with their fields, in the order they were made.
    fn promise_shapes(&self) -> Vec<(DefId, Vec<ShapeField>)> {
        let mut defs = crate::body::lazy_std::defs_of(self, crate::units::kind::ADT);
        defs.sort_unstable();
        (defs.into_iter().map(|i| DefId(i as u32)))
            .filter(|&d| self.seen_anon(d).is_some())
            .filter_map(|d| {
                let a = self.adt(d)?;
                Some((d, a.fields.iter().map(crate::anon::shape_field).collect()))
            })
            .collect()
    }
}
