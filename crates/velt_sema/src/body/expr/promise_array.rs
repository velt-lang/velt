//! The element type of an array literal of promises (`[fa(), fb()]`, the argument of
//! `Promise.all` and `Promise.allSettled`), plain or with spreads (`spread_array`).
//!
//! One rule joins the elements' types ([`FnCx::join_promises`]): promises of one value type
//! that reject with different errors are promises rejecting with the union of them (`[fa(),
//! fb()]` is `Promise<string, A | B>[]`, and `Promise.all` of it rejects with `A | B`), as TS
//! has no error types to tell them apart; and a `Promise<never>` (`Promise.reject(e)`) never
//! resolves, so it fits any value type: the other elements say what the value is
//! (`[Promise.reject(e), Promise.resolve(1)]` is `Promise<number, Error>[]`, #4362). Arrays of
//! such promises join by their elements (`[[Promise.reject(e)], [Promise.resolve(1)]]` is a
//! `Promise<number, Error>[][]`), and `null` and `undefined` stay allowed.

use velt_syntax::ast;

use crate::anon::ShapeField;
use crate::body::narrow::nothing_word;
use crate::body::{FnCx, Want};
use crate::defs::FieldInfo;
use crate::hir::{self, AdtKind, DefId, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Element type of an array literal of promises (or containers of them,
    /// [`Self::promise_elems`]) whose first element is of type `first`: the elements' types
    /// joined, or `None` when one doesn't join (the caller types the rest). Checks the elements
    /// into `out`; a `null` or `undefined` element is left to the caller (`first` allows it).
    /// `shape`: the tuple type the elements are expected to be, still being inferred
    /// (`[Promise<A>, Promise<B>][]`): each element is checked against it on its own, so the
    /// rows join place by place.
    pub(super) fn common_rejection(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        first: TyId,
        shape: Option<TyId>,
    ) -> Option<TyId> {
        // A first `Promise<never>` says nothing about the other elements' value. A container's
        // type isn't a hint either: a nested literal checked against `Promise<number>[]` could
        // no longer hold a `Promise.reject(e)`; typed on its own, it joins.
        let core = self.cx.ty.core(first).unwrap_or(first);
        let promise = matches!(self.cx.ty.kind(core), TyKind::Promise(..));
        let hint = shape.or((promise && !self.never_valued(first)).then_some(first));
        let mut elem = first;
        for (i, e) in elems.iter().enumerate() {
            if out[i].is_none() {
                if nothing_word(e).is_some() {
                    continue;
                }
                out[i] = Some(self.expr(e, hint, Want::Move));
            }
            let t = out[i].as_ref().map_or(first, |h| h.ty);
            elem = self.join_promises(elem, t)?;
        }
        Some(elem)
    }

    /// The one type of promises (or arrays of them) of types `a` and `b` (module docs): the same
    /// value type, or `never` on one side; errors joined. `None` when they don't join.
    pub(super) fn join_promises(&mut self, a: TyId, b: TyId) -> Option<TyId> {
        if a == b {
            return Some(a);
        }
        let (na, nb) = (self.cx.ty.nothing_of(a), self.cx.ty.nothing_of(b));
        if na.is_some() || nb.is_some() {
            let ca = self.cx.ty.core(a).unwrap_or(a);
            let cb = self.cx.ty.core(b).unwrap_or(b);
            let j = self.join_promises(ca, cb)?;
            let n = match (na, nb) {
                (Some(x), Some(y)) => x.join(y),
                (Some(x), None) | (None, Some(x)) => x,
                (None, None) => return Some(j),
            };
            return Some(self.cx.ty.option_of(j, n));
        }
        let never = self.cx.ty.never;
        match (self.cx.ty.kind(a).clone(), self.cx.ty.kind(b).clone()) {
            (TyKind::Promise(va, ea), TyKind::Promise(vb, eb)) => {
                let value = if va == vb || vb == never {
                    va
                } else if va == never {
                    vb
                } else {
                    return None;
                };
                let errors: Vec<TyId> = [ea, eb].into_iter().filter(|e| *e != never).collect();
                let err = self.cx.error_union(&errors).unwrap_or(never);
                Some(self.cx.ty.promise_rejecting(value, err))
            }
            // The containers join place by place: an array by its elements, a tuple element by
            // element, a generic type by its type arguments, an anonymous object type field by
            // field.
            (TyKind::Array(x), TyKind::Array(y)) => {
                let j = self.join_promises(x, y)?;
                Some(self.cx.ty.array(j))
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) if xs.len() == ys.len() => {
                let js = self.join_each(&xs, &ys)?;
                Some(self.cx.ty.intern(TyKind::Tuple(js)))
            }
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if d == e && xs.len() == ys.len() => {
                // A type argument `never` is a field's `Promise<A>` given `Promise.reject(e)`
                // (`Pair<never, string>`, `never_fields`): it fits the other side's, as a
                // `Promise<never>` fits any value type.
                let js = (xs.iter().zip(&ys))
                    .map(|(&x, &y)| match (x == never, y == never) {
                        (true, _) => Some(y),
                        (_, true) => Some(x),
                        _ => self.join_promises(x, y),
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(self.cx.ty.intern(TyKind::Adt(d, js)))
            }
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if self.cx.same_anon_shape(d, e) => {
                self.join_anon((d, &xs), (e, &ys))
            }
            // Functions of the same parameters (`fn_array`), but that one may be called without some:
            // their results joined, throwing what either throws.
            (
                TyKind::FnPtr {
                    params: pa,
                    ret: ra,
                    throws: ta,
                    rest: sa,
                },
                TyKind::FnPtr {
                    params: pb,
                    ret: rb,
                    throws: tb,
                    rest: sb,
                },
            ) if sa == sb && pa.len() == pb.len() => {
                let params = (pa.iter().zip(&pb))
                    .map(|(&x, &y)| self.join_param(x, y))
                    .collect::<Option<Vec<_>>>()?;
                // Results join only as promises do (a function giving `T | null` is no function
                // giving `T`).
                let promises = matches!(
                    (self.cx.ty.kind(ra), self.cx.ty.kind(rb)),
                    (TyKind::Promise(..), TyKind::Promise(..))
                );
                let ret = match ra == rb {
                    true => ra,
                    false if promises => self.join_promises(ra, rb)?,
                    false => return None,
                };
                let errors: Vec<TyId> = [ta, tb].into_iter().filter(|e| *e != never).collect();
                let throws = self.cx.error_union(&errors).unwrap_or(never);
                Some(self.cx.ty.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest: sa,
                }))
            }
            _ => None,
        }
    }

    /// The type of a parameter that is an `x` in one function and a `y` in another, for values of
    /// both: the same, or the one that may not be left out.
    fn join_param(&mut self, x: TyId, y: TyId) -> Option<TyId> {
        let mut given = |t: TyId| crate::body::defaults::without_undefined(self.cx, t);
        match x == y || given(y) == Some(x) {
            true => Some(x),
            false => (given(x) == Some(y)).then_some(y),
        }
    }

    /// [`Self::join_promises`] of each pair of `xs` and `ys` (the same type also joins).
    fn join_each(&mut self, xs: &[TyId], ys: &[TyId]) -> Option<Vec<TyId>> {
        (xs.iter().zip(ys))
            .map(|(&x, &y)| self.join_promises(x, y))
            .collect()
    }

    /// Does `t` hold a promise where [`Self::join_promises`] looks: itself, or through arrays,
    /// tuples, a generic type's arguments and an object type's fields (`null` and `undefined`
    /// allowed)?
    pub(super) fn promise_elems(&self, t: TyId) -> bool {
        self.promise_leaf(t, &[], 0, &mut vec![], &|_, _| true)
    }

    /// Does `t` hold a `Promise<never>` where [`Self::join_promises`] looks? Its place tells
    /// nothing about the value type of the elements next to it.
    pub(super) fn never_valued(&self, t: TyId) -> bool {
        let never = self.cx.ty.never;
        self.promise_leaf(t, &[], 0, &mut vec![], &|v, _| v == never)
    }

    /// Is `t` a container of promises (not a promise itself)? Its type is no hint for the
    /// element or branch next to it, which joins with it once both are checked.
    pub(super) fn promise_container(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        !matches!(self.cx.ty.kind(core), TyKind::Promise(..)) && self.promise_elems(t)
    }

    /// Does `t` hold a promise `Promise<v, e>` with `test(v, e)`, through the containers
    /// [`Self::join_promises`] joins? `env`: the type arguments of the object type whose field
    /// `t` is (a field's `T` is its argument); `seen`: the object types entered, each once.
    fn promise_leaf(
        &self,
        t: TyId,
        env: &[TyId],
        depth: u32,
        seen: &mut Vec<DefId>,
        test: &dyn Fn(TyId, TyId) -> bool,
    ) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        if depth > 8 {
            return false;
        }
        let arg = |x: TyId| match *self.cx.ty.kind(x) {
            TyKind::Param(i) => env.get(i as usize).copied().unwrap_or(x),
            _ => x,
        };
        match self.cx.ty.kind(t) {
            &TyKind::Promise(v, e) => test(arg(v), e),
            &TyKind::Param(i) => match env.get(i as usize) {
                Some(&x) => self.promise_leaf(x, &[], depth + 1, seen, test),
                None => false,
            },
            &TyKind::Array(x) => self.promise_leaf(x, env, depth + 1, seen, test),
            TyKind::Tuple(xs) => {
                (xs.iter()).any(|&x| self.promise_leaf(x, env, depth + 1, seen, test))
            }
            TyKind::Adt(d, xs) => {
                let (d, xs) = (*d, xs.clone());
                if (xs.iter()).any(|&x| self.promise_leaf(x, env, depth + 1, seen, test)) {
                    return true;
                }
                // An object type's fields (`{ p: Promise<T> }`), with its arguments for its `T`.
                if !self.object_type(d) || seen.contains(&d) {
                    return false;
                }
                seen.push(d);
                let args: Vec<TyId> = xs.iter().map(|&x| arg(x)).collect();
                let fields: Vec<TyId> = self
                    .cx
                    .adt(d)
                    .map_or(vec![], |a| a.fields.iter().map(|f| f.ty).collect());
                (fields.into_iter()).any(|f| self.promise_leaf(f, &args, depth + 1, seen, test))
            }
            _ => false,
        }
    }

    /// Is `d` an object type (an anonymous one, a field-only interface or a struct), whose
    /// fields the promise join looks through?
    fn object_type(&self, d: DefId) -> bool {
        self.cx.adt(d).is_some_and(|a| a.kind != AdtKind::Class)
    }

    /// Two anonymous object types of one shape (`{ p: Promise<never, Error> }` and `{ p:
    /// Promise<number> }`), joined field by field.
    fn join_anon(&mut self, (d, xs): (DefId, &[TyId]), (e, ys): (DefId, &[TyId])) -> Option<TyId> {
        let field_tys = |s: &mut Self, d: DefId, xs: &[TyId]| {
            let fields = s.cx.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
            (fields.iter())
                .map(|f| (f.clone(), s.cx.subst(f.declared, xs)))
                .collect::<Vec<_>>()
        };
        let (fa, fb) = (field_tys(self, d, xs), field_tys(self, e, ys));
        let mut shape = vec![];
        for ((f, x), (_, y)) in fa.iter().zip(&fb) {
            let ty = self.join_promises(*x, *y)?;
            shape.push(ShapeField {
                name: f.name.clone(),
                ty,
                readonly: f.readonly,
                optional: f.optional,
            });
        }
        Some(self.cx.anon_type_with(&shape, self.module))
    }

    /// The slots of an object literal's type that no field or expected type fixed, given
    /// `never` where a field's value has `never` (`p: Promise<A>` given `Promise.reject(e)`), as
    /// `tsc` infers it (#4362). Then the promise sites of a generic object type's fields: a
    /// value rejecting with errors seeded its field's site while the field's type was still
    /// being inferred (`One<A>` expected, `p: bad()`), when no site matched it (`prop_value`),
    /// so it seeds it again with the field types now known (`o6(c ? { p: bad() } : { p })`).
    pub(super) fn never_fields(
        &mut self,
        fields: &[FieldInfo],
        values: &[Option<hir::Expr>],
        slots: &mut [Option<TyId>],
    ) {
        if slots.is_empty() {
            return;
        }
        let mut found = vec![];
        for (f, h) in fields.iter().zip(values) {
            if let Some(h) = h {
                self.never_at(f.ty, h.ty, &mut found);
            }
        }
        for k in found {
            if let Some(s @ None) = slots.get_mut(k) {
                *s = Some(self.cx.ty.never);
            }
        }
        let never = self.cx.ty.never;
        let error = self.cx.ty.error;
        let args: Vec<TyId> = slots.iter().map(|s| s.unwrap_or(error)).collect();
        for (f, h) in fields.iter().zip(values) {
            let Some(h) = h else { continue };
            // Only a value holding a promise that rejects, or a `Promise<never>`, seeds.
            if !self.promise_leaf(h.ty, &[], 0, &mut vec![], &|v, e| e != never || v == never) {
                continue;
            }
            let fty = self.cx.subst(f.ty, &args);
            let outer = self.set_target(self.cx.decl_site(f.span, f.declared));
            self.cx.seed_promise_site(h.ty, fty);
            self.set_target(outer);
        }
    }
}
