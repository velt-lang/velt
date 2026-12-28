//! Read-only arrays inside other types (#3061): `Promise<number[]>` where
//! `Promise<readonly number[]>` is expected, `number[][]` as `readonly (readonly number[])[]`,
//! `{ xs: number[] }` as `{ xs: readonly number[] }`, `[number[], string]` as
//! `[readonly number[], string]`. The two are one type once read-only arrays are erased before
//! lowering (`crate::readonly`), so the value converts as itself, an `Upcast`, when every
//! difference is a mutable array where a read-only one is expected (read-only where mutable is
//! expected in a function's parameter), as TypeScript allows; the other way is refused, as
//! TS4104 is.

use rustc_hash::FxHashMap;

use super::readonly_array_cast::ReadonlyCast;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, AdtKind, TyId, TyKind};
use crate::type_walk::Walked;

impl FnCx<'_, '_> {
    /// `h` where `exp` is expected, when the two differ only in read-only arrays inside them.
    pub(super) fn readonly_nested_value(&mut self, h: hir::Expr, exp: TyId) -> ReadonlyCast {
        if !self.cx.ty.has_readonly_arrays() || !self.cx.erased_alike(h.ty, exp) {
            return ReadonlyCast::Other(h);
        }
        if !self.cx.readonly_widens(h.ty, exp, true, 0) {
            return ReadonlyCast::Refused(h);
        }
        let span = h.span;
        ReadonlyCast::Done(self.mk(hir::ExprKind::Upcast(Box::new(h)), exp, span))
    }
}

impl FnCx<'_, '_> {
    /// `h`, which converts to `exp` in no other way, where `exp` holds read-only arrays: as an
    /// `exp` with mutable ones, which is an `exp` as it is. So convert
    /// - an iterator or iterable (a `Generator<T[]>` as an `Iterable<readonly T[]>`);
    /// - an object to one whose fields are `readonly` too;
    /// - an object with functions beside its arrays (`{ f: () => void; xs: T[] }` as `{ f: () =>
    ///   void; xs: readonly T[] }`, #5944): the conversion to the mutable form carries what they
    ///   throw from site to site, or makes the copy that a missing optional field needs.
    pub(super) fn by_mutable_form(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.ty.has_readonly_arrays() || self.cx.ty.has_error(h.ty) {
            return Err(h);
        }
        // A tuple is a view as a read-only array, or refused (`tuple_to_array`): as a mutable one
        // it would be copied.
        let core = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        if matches!(self.cx.ty.kind(core), TyKind::Tuple(_)) {
            return Err(h);
        }
        // `readonly` fields, or a field-only interface: as the object type of its fields first
        // (`crate::readonly`).
        if let TyKind::Adt(d, args) = self.cx.ty.kind(exp).clone() {
            if let Some((t, template)) = self.cx.readonly_twins.get(&d).cloned() {
                let args = match template {
                    Some(ts) => ts.iter().map(|&t| self.cx.subst(t, &args)).collect(),
                    None => args,
                };
                let twin = self.cx.ty.intern(TyKind::Adt(t, args));
                if h.ty == twin {
                    return Err(h);
                }
                let h = self.try_coerce(h, twin)?;
                return self.try_coerce(h, exp);
            }
        }
        let plain = self.cx.plain_arrays(exp);
        if plain == exp || plain == h.ty || !self.cx.readonly_widens(plain, exp, true, 0) {
            return Err(h);
        }
        let h = self.try_coerce(h, plain)?;
        let span = h.span;
        Ok(self.mk(hir::ExprKind::Upcast(Box::new(h)), exp, span))
    }
}

/// The object types [`Ctx::erased_alike`] replaces, kept from one check to the next (a check
/// made them again for every coercion: a program's every anonymous object type, at each one).
#[derive(Clone, Default)]
pub(crate) struct EraseTwins {
    /// The lengths of `array_twins`, `readonly_twins` and `field_only_of` it was made from.
    lens: Option<(usize, usize, usize)>,
    twins: FxHashMap<hir::DefId, (hir::DefId, Option<Vec<TyId>>)>,
}

impl Ctx<'_> {
    /// Are `a` and `b` different types that are one type once read-only arrays are mutable (and
    /// object types holding them their twins, `Ctx::array_twins`)? Not `readonly` fields or a
    /// frozen object's type: those conversions are decided elsewhere (`unfreezes`).
    pub(crate) fn erased_alike(&mut self, a: TyId, b: TyId) -> bool {
        if a == b {
            return false;
        }
        // What function types inside them throw is compared too: one whose error type its target
        // doesn't carry would be called with the wrong error layout, so function types that
        // differ in it (`Map<string, (x: readonly T[]) => number>`, two sites inferred apart)
        // are left to the conversions that carry errors from site to site.
        let (ea, eb) = self.erased_pair(a, b);
        if ea == eb {
            return true;
        }
        // A union is a type of its own members, erased alike where they are one by one. (Not a
        // member and a union whose members are one array once erased, `crate::array_rest`.)
        self.holds_union(ea)
            && (self.plain_arrays(ea) == self.plain_arrays(eb)
                && (self.readonly_widens(a, b, true, 0) || self.readonly_widens(b, a, true, 0))
                || crate::collect::same_shape::alike(self, a, b))
    }

    fn holds_union(&self, t: TyId) -> bool {
        let mut found = false;
        self.ty.visit(t, &mut |k| {
            found |= matches!(k, TyKind::Adt(d, _) if self.enum_info(*d).is_some_and(|e| e.is_union));
        });
        found
    }

    /// [`Self::erased_alike`] but for what function types throw: for the message of a refusal
    /// only (TS4104), which must not depend on how errors are inferred.
    pub(crate) fn erased_alike_but_errors(&mut self, a: TyId, b: TyId) -> bool {
        if a == b {
            return false;
        }
        let (ea, eb) = self.erased_pair(a, b);
        // Two object types whose function fields throw differently (`{ it: () => number }` written
        // twice, each with an error-set variable of its own) are two definitions: field by field.
        ea == eb
            || self.ty.without_error_types(ea) == self.ty.without_error_types(eb)
            || self.readonly_widens(ea, eb, true, 0)
    }

    /// `a` and `b` with read-only arrays mutable and object types holding them their twins.
    fn erased_pair(&mut self, a: TyId, b: TyId) -> (TyId, TyId) {
        let lens = (
            self.array_twins.len(),
            self.readonly_twins.len(),
            self.field_only_of.len(),
        );
        if self.erase_twins.lens != Some(lens) {
            let mut twins: FxHashMap<_, _> = (self.array_twins.iter())
                .map(|(&d, &t)| (d, (t, None)))
                .collect();
            // A field-only interface's object type is the anonymous one of its fields (`P` and
            // `{ xs: readonly number[] }`), whose own twin has mutable arrays.
            for (&d, (t, template)) in &self.readonly_twins {
                if self.field_only_of.contains_key(&d) {
                    let t = self.array_twins.get(t).copied().unwrap_or(*t);
                    twins.insert(d, (t, template.clone()));
                }
            }
            self.erase_twins = EraseTwins {
                lens: Some(lens),
                twins,
            };
        }
        let twins = &self.erase_twins.twins;
        let mut cache = FxHashMap::default();
        let ea = crate::readonly::erase_ty(&mut self.ty, twins, &mut cache, a);
        let eb = crate::readonly::erase_ty(&mut self.ty, twins, &mut cache, b);
        (ea, eb)
    }

    /// `t` with its read-only arrays mutable, also inside the object types it names (each the
    /// twin of its own, `Ctx::array_twins`: `{ inner: In }` where `In = { xs: readonly T[] }`).
    pub(crate) fn plain_arrays(&mut self, t: TyId) -> TyId {
        self.plain_arrays_in(t, 0, &mut Walked::default())
    }

    /// [`Self::plain_arrays`] inside `unions` unions: a recursive one has itself as a part.
    fn plain_arrays_in(&mut self, from: TyId, unions: u32, walked: &mut Walked<TyId>) -> TyId {
        if !self.ty.has_readonly_arrays() || unions > 32 {
            return from;
        }
        if let Some(r) = walked.known(from) {
            return r;
        }
        let t = self.ty.mutable_twin(from);
        // The union of its members', which is one type whichever of them it was written with.
        if let Some(members) = self.union_members(t) {
            let plain: Vec<TyId> = (members.iter())
                .map(|&m| self.plain_arrays_in(m, unions + 1, walked))
                .collect();
            let r = match plain == members {
                true => t,
                false => self.union_of(&plain, false, velt_common::Span::DUMMY),
            };
            walked.done(from, r);
            return r;
        }
        let k = self.ty.kind(t).clone();
        let k = match k {
            TyKind::Adt(d, args) => {
                let d = self.array_twins.get(&d).copied().unwrap_or(d);
                let args = args
                    .iter()
                    .map(|a| self.plain_arrays_in(*a, unions, walked))
                    .collect();
                TyKind::Adt(d, args)
            }
            k => crate::types::map_children(&k, &mut |x| self.plain_arrays_in(x, unions, walked)),
        };
        let r = self.ty.intern(k);
        walked.done(from, r);
        r
    }

    /// Does a class field of type `have` provide an interface field of type `want` that differs
    /// only in read-only arrays, a mutable one where `want` has a read-only one (`xs: number[]`
    /// for `xs: readonly number[]`, `number[][]` for `readonly (readonly number[])[]`)? The
    /// field's getter gives its value, an out position.
    pub(crate) fn readonly_field_fits(&mut self, have: TyId, want: TyId) -> bool {
        self.ty.has_readonly_arrays()
            && self.erased_alike(have, want)
            && self.readonly_widens(have, want, true, 0)
    }

    /// May a subclass declare a field of its base class, of type `want`, again with type `have`, which
    /// is assignable to it and differs in read-only arrays alone? [`Self::readonly_field_fits`], and
    /// what function types in the two throw becomes one set (`Ctx::same_ty`), as they are one field.
    pub(crate) fn readonly_redeclares(&mut self, have: TyId, want: TyId) -> bool {
        if self.readonly_field_fits(have, want) {
            return true;
        }
        if !self.ty.has_readonly_arrays() || !self.readonly_widens(have, want, true, 0) {
            return false;
        }
        let (have, want) = self.erased_pair(have, want);
        self.same_ty(have, want)
    }

    /// Is `d` an object type's def: anonymous, or a field-only interface's?
    fn is_object_def(&self, d: crate::hir::DefId) -> bool {
        self.adt(d).is_some_and(|x| x.kind == AdtKind::Anon) || self.field_only_of.contains_key(&d)
    }

    /// Does a value of `from` convert to `to` as itself, read-only arrays aside: every
    /// position where one is read-only and the other is not takes a mutable array for a
    /// read-only one (`out`: a position values come out of), or a read-only one for a
    /// mutable one in a function's parameter (`!out`)?
    pub(crate) fn readonly_widens(&mut self, from: TyId, to: TyId, out: bool, depth: u32) -> bool {
        if from == to {
            return true;
        }
        // Being compared already, further out: it holds unless something else fails
        // (coinductive, as for a recursive type's next node).
        if self.readonly_widening.contains(&(from, to, out)) {
            return true;
        }
        if depth > 64 {
            return false;
        }
        self.readonly_widening.push((from, to, out));
        let ok = self.readonly_widens_step(from, to, out, depth);
        self.readonly_widening.pop();
        ok
    }

    fn readonly_widens_step(&mut self, from: TyId, to: TyId, out: bool, depth: u32) -> bool {
        let (rf, rt) = (
            self.ty.is_readonly_array(from),
            self.ty.is_readonly_array(to),
        );
        if rf != rt && rf == out {
            return false;
        }
        let d = depth + 1;
        if let Some(fits) = self.array_rest_widens(from, to, out, d) {
            return fits;
        }
        let all = |cx: &mut Self, xs: &[TyId], ys: &[TyId], out: bool| {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys)
                    .all(|(x, y)| cx.readonly_widens(*x, *y, out, d))
        };
        // Generators and iterators (`Generator<T[]>` as `Generator<readonly T[]>`): what they
        // yield comes out, the argument of `next` goes in. What they throw is left to the
        // comparison, as for a function.
        if let (Some((g, xs)), Some((h, ys))) =
            (self.generator_result(from), self.generator_result(to))
        {
            let next = |ts: &[TyId]| ts.get(2).copied();
            return g == h
                && all(self, &xs[..1], &ys[..1], out)
                && match (next(&xs), next(&ys)) {
                    (Some(n), Some(m)) => self.readonly_widens(n, m, !out, d),
                    (n, m) => n == m,
                };
        }
        // A union (`T[] | string` as `readonly T[] | string`): each member is one of the other's.
        if let (Some(xs), Some(ys)) = (self.union_members(from), self.union_members(to)) {
            let mut left = ys;
            return xs.len() == left.len()
                && xs.into_iter().all(|x| {
                    let same = left.iter().position(|&y| y == x);
                    let at = same.or_else(|| {
                        (0..left.len()).find(|&i| self.readonly_widens(x, left[i], out, d))
                    });
                    at.map(|i| left.swap_remove(i)).is_some()
                });
        }
        match (self.ty.kind(from).clone(), self.ty.kind(to).clone()) {
            (TyKind::Array(a), TyKind::Array(b))
            | (TyKind::Option(a, _), TyKind::Option(b, _))
            | (TyKind::Shared(a), TyKind::Shared(b)) => self.readonly_widens(a, b, out, d),
            (TyKind::Promise(a, x), TyKind::Promise(b, y)) => {
                self.readonly_widens(a, b, out, d) && self.readonly_widens(x, y, out, d)
            }
            (TyKind::Map(a, x), TyKind::Map(b, y)) => {
                self.readonly_widens(a, b, out, d) && self.readonly_widens(x, y, out, d)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => all(self, &xs, &ys, out),
            (
                TyKind::FnPtr {
                    params: p, ret: r, ..
                },
                TyKind::FnPtr {
                    params: q, ret: s, ..
                },
            ) => {
                // What they throw is not compared here: where it differs, `readonly_nested_value`
                // converts by the rules for function values' errors.
                all(self, &p, &q, !out) && self.readonly_widens(r, s, out, d)
            }
            // `Map`, `Set` or `Record` at other arguments: element by element, as TypeScript
            // does. A class's arguments may sit in a function's parameter (`cb: (x: T) => void`),
            // so they must be the same.
            (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) if a == b && !self.is_object_def(a) => {
                let container = ["Map", "Set", "Record"]
                    .iter()
                    .any(|n| self.prelude_adt(n) == Some(a));
                container && all(self, &xs, &ys, out)
            }
            // Object types (anonymous, or a field-only interface's), also one at other arguments
            // (`Box<number[]>` as `Box<readonly number[]>`): field by field, by name, so an
            // argument in a function field's parameter goes the other way. Others that lowering
            // sees as one type have no fields to differ in.
            (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) => {
                let fields = |cx: &Self, d| {
                    cx.adt(d).filter(|_| cx.is_object_def(d)).map(|x| {
                        (x.fields.iter())
                            .map(|f| (f.name.clone(), f.ty))
                            .collect::<Vec<_>>()
                    })
                };
                let (Some(fa), Some(fb)) = (fields(self, a), fields(self, b)) else {
                    return false;
                };
                fa.len() == fb.len()
                    && fa.iter().all(|(n, t)| {
                        let Some((_, u)) = fb.iter().find(|(m, _)| m == n) else {
                            return false;
                        };
                        let (t, u) = (self.subst(*t, &xs), self.subst(*u, &ys));
                        self.readonly_widens(t, u, out, d)
                    })
            }
            // An interface value at other arguments (`Holder<readonly T[]>` as `Holder<T[]>`),
            // or another kind: not one value of the other type.
            _ => false,
        }
    }
}
