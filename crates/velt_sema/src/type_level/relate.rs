//! The assignability relation of conditional types (`C extends E`), with `infer` placeholders
//! bound on the way, as TypeScript relates types under `--strict`: literals to their base,
//! `boolean` as `true | false`, unions member-wise, object types structurally, function
//! parameters contravariantly.

use velt_common::Span;

use super::{INFER_BASE, UNKNOWN, WILDCARD};
use crate::anon::ShapeField;
use crate::any::Dynamic;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, LitValue, Nothing, TyId, TyKind};

/// What each `infer X` of a pattern found while it is related: candidates in covariant
/// positions (a union) and in contravariant ones (function parameters: an intersection).
#[derive(Clone, Default)]
pub(super) struct Slots {
    co: Vec<Option<TyId>>,
    contra: Vec<Vec<TyId>>,
    /// Relating inside a function parameter (an odd number of them).
    flipped: bool,
    /// The object types being related: a recursive type meets its pair again, and holds there.
    relating: Vec<(TyId, TyId)>,
    /// Only types are related, no value is taken as the other type: a function type whose result nobody
    /// takes, or with more parameters that a call may leave out, extends one that says so. A function of
    /// the one type can't be called as one of the other without a conversion.
    pub(super) types_only: bool,
}

impl Slots {
    pub(super) fn new(n: usize) -> Self {
        Slots {
            co: vec![None; n],
            contra: vec![vec![]; n],
            flipped: false,
            relating: vec![],
            types_only: false,
        }
    }
}

impl Ctx<'_> {
    /// Is `s` assignable to `p`, as a conditional type relates them?
    pub(crate) fn form_assignable(&mut self, s: TyId, p: TyId) -> bool {
        self.relate(s, p, &mut Slots::new(0))
    }

    /// [`Self::relate`] for a tuple `p` with an array rest: a tuple, with one or without, whose
    /// elements fit by position. Any other array may have fewer elements.
    fn relate_to_array_rest(&mut self, s: TyId, p: TyId, slots: &mut Slots) -> bool {
        let Some(target) = self.ty.array_rest_of(p).cloned() else {
            return false;
        };
        let (fixed, rest) = match (self.ty.array_rest_of(s).cloned(), self.ty.kind(s)) {
            (Some((fixed, rest)), _) => (fixed, Some(rest)),
            (None, TyKind::Tuple(xs)) => (xs.clone(), None),
            _ => return false,
        };
        fixed.len() >= target.0.len()
            && (fixed.iter().enumerate()).all(|(i, x)| {
                let y = Self::array_rest_at(&target, i);
                self.relate(*x, y, slots)
            })
            && rest.is_none_or(|r| self.relate(r, target.1, slots))
    }

    /// Does `null` / `undefined` extend `p`?
    pub(super) fn relate_nothing(&self, n: Nothing, p: TyId) -> bool {
        if matches!(self.dynamic(p), Some(Dynamic::Any | Dynamic::Unknown)) {
            return true;
        }
        match *self.ty.kind(p) {
            TyKind::Param(WILDCARD | UNKNOWN) => true,
            // `undefined extends void`.
            TyKind::Unit => n == Nothing::Undefined,
            TyKind::Option(_, m) => n.within(m),
            _ => false,
        }
    }

    /// Is `s` assignable to `p` (TypeScript's relation, structural for object types), binding
    /// the `infer` placeholders `p` holds into `slots`?
    pub(super) fn relate(&mut self, s: TyId, p: TyId, slots: &mut Slots) -> bool {
        if s == p {
            return true;
        }
        let pk = self.ty.kind(p).clone();
        if let TyKind::Param(i) = pk {
            if i == WILDCARD || i == UNKNOWN {
                return true;
            }
            if i >= INFER_BASE {
                let i = (i - INFER_BASE) as usize;
                if slots.flipped {
                    if !slots.contra[i].contains(&s) {
                        slots.contra[i].push(s);
                    }
                    return true;
                }
                let slot = &mut slots.co[i];
                *slot = Some(match *slot {
                    Some(prev) if prev != s => self.union_with(&[prev, s], None, Span::default()),
                    _ => s,
                });
                return true;
            }
        }
        if s == self.ty.never || s == self.ty.error || p == self.ty.error {
            return true;
        }
        // `any` and `unknown` written in a type bound (patterns have placeholders for them).
        if matches!(self.dynamic(p), Some(Dynamic::Any | Dynamic::Unknown)) {
            return true;
        }
        // `[any] extends [string]`: `any` is assignable to everything.
        if self.dynamic(s) == Some(Dynamic::Any) {
            return true;
        }
        let sk = self.ty.kind(s).clone();
        match sk {
            // `any` is assignable to everything, `unknown` only to `any` and `unknown` (above).
            TyKind::Param(WILDCARD) => return true,
            TyKind::Param(UNKNOWN) => return false,
            // `boolean` is `true | false`.
            TyKind::Bool if !matches!(pk, TyKind::Bool) => {
                let t = self.lit_type(LitValue::Bool(true));
                let f = self.lit_type(LitValue::Bool(false));
                return self.relate(t, p, slots) && self.relate(f, p, slots);
            }
            _ => {}
        }
        if let TyKind::Option(sp, sn) = sk {
            let nothings: &[Nothing] = match sn {
                Nothing::Both => &[Nothing::Null, Nothing::Undefined],
                Nothing::Null => &[Nothing::Null],
                Nothing::Undefined => &[Nothing::Undefined],
            };
            return nothings
                .iter()
                .all(|n| self.relate_nothing(*n, p) || self.binds_nothing(p))
                && self.relate(sp, p, slots);
        }
        if let Some(ms) = self.union_members(s) {
            return ms.into_iter().all(|m| self.relate(m, p, slots));
        }
        if let TyKind::Option(pp, _) = pk {
            return self.relate(s, pp, slots);
        }
        if let Some(ms) = self.union_members(p) {
            for m in ms {
                let saved = slots.clone();
                if self.relate(s, m, slots) {
                    return true;
                }
                *slots = saved;
            }
            return false;
        }
        match (sk, pk) {
            (_, TyKind::Dyn(..)) if self.dynamic(p) == Some(Dynamic::Object) => {
                self.is_object_ty(s)
            }
            (TyKind::FnPtr { .. } | TyKind::Closure(_), TyKind::Dyn(..))
                if self.dynamic(p) == Some(Dynamic::Function) =>
            {
                true
            }
            (_, TyKind::Adt(pd, _)) if self.is_structural_object(pd) => {
                self.relate_fields(s, p, slots)
            }
            // A number literal is a `number` (Velt's integer literal types included).
            (TyKind::Literal(LitValue::Int(..)), TyKind::Float(_) | TyKind::Int(_))
            | (TyKind::Literal(LitValue::Float(..)), TyKind::Float(_)) => true,
            // `1` and `1.0` are one literal type in TypeScript: number literals compare by value.
            (TyKind::Literal(a), TyKind::Literal(b)) => {
                matches!((num_value(&a), num_value(&b)), (Some(x), Some(y)) if x == y)
            }
            (TyKind::Literal(v), _) => self.lit_base(&v) == p,
            (_, TyKind::Array(_)) if self.ty.array_rest_of(p).is_some() => {
                self.relate_to_array_rest(s, p, slots)
            }
            // A read-only array is no mutable one (#3061); a mutable one is a read-only one.
            (TyKind::Array(a), TyKind::Array(b)) => {
                (!self.ty.is_readonly_array(s) || self.ty.is_readonly_array(p))
                    && self.relate(a, b, slots)
            }
            (TyKind::Tuple(a), TyKind::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| self.relate(*x, *y, slots))
            }
            (TyKind::Tuple(a), TyKind::Array(b)) => a.iter().all(|x| self.relate(*x, b, slots)),
            (TyKind::Promise(a, _), TyKind::Promise(b, _))
            | (TyKind::Shared(a), TyKind::Shared(b))
            | (TyKind::Ptr(a), TyKind::Ptr(b)) => self.relate(a, b, slots),
            (TyKind::Map(a1, a2), TyKind::Map(b1, b2)) => {
                self.relate(a1, b1, slots) && self.relate(a2, b2, slots)
            }
            (
                TyKind::FnPtr {
                    params: sp,
                    ret: sr,
                    rest: s_rest,
                    ..
                },
                TyKind::FnPtr {
                    params: pp,
                    ret: pr,
                    rest: p_rest,
                    ..
                },
            ) => {
                let ok = match (s_rest, p_rest) {
                    (false, true) => self.relate_to_rest(&sp, &pp, slots),
                    (true, _) => self.relate_from_rest(&sp, &pp, p_rest, slots),
                    // More than the pattern has where a call may leave them out (`b?: string`).
                    (false, false) => {
                        let may_miss = |x: &TyId| slots.types_only && self.may_be_left_out(*x);
                        sp.iter().skip(pp.len()).all(may_miss)
                            && sp
                                .iter()
                                .zip(&pp)
                                .all(|(x, y)| self.relate_param(*x, *y, slots))
                    }
                };
                let untaken = slots.types_only && pr == self.ty.unit;
                ok && (untaken || self.relate(sr, pr, slots))
            }
            // A function with members is its function (`crate::callables`).
            (TyKind::Adt(..), TyKind::FnPtr { .. }) => match self.call_type(s) {
                Some(f) => self.relate(f, p, slots),
                None => false,
            },
            (_, TyKind::Adt(..)) if self.record_type_args(p).is_some() => {
                self.relate_to_record(s, p, slots)
            }
            (TyKind::Adt(sd, sa), TyKind::Adt(pd, pa))
            | (TyKind::Dyn(sd, sa), TyKind::Dyn(pd, pa))
                if sd == pd && sa.len() == pa.len() =>
            {
                sa.iter().zip(&pa).all(|(x, y)| self.relate(*x, *y, slots))
            }
            // A subclass is its base class (`T extends Base` takes a `Sub`, `E extends Error`
            // a `class NotFound extends Error`).
            (TyKind::Adt(sd, _), TyKind::Adt(pd, _)) if self.class_extends(sd, pd) => {
                match self.base_of(s) {
                    Some(b) => self.relate(b, p, slots),
                    None => false,
                }
            }
            // A subclass's object as a class's view (`crate::class_views`).
            (TyKind::Adt(..), TyKind::Dyn(pd, pa)) if self.is_view(pd) => {
                match self.find_impl(s, pd) {
                    Some((_, sa, _)) => sa.iter().zip(&pa).all(|(x, y)| self.relate(*x, *y, slots)),
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Does type argument `s` satisfy the type bound `c` (`T extends c`, `Generics::constraints`)
    /// as TypeScript relates them? `c` with type parameters still unknown is not tested.
    pub(crate) fn satisfies_constraint(&mut self, s: TyId, c: TyId) -> bool {
        if self.dynamic(s) == Some(Dynamic::Any) || self.has_type_params(c) {
            return true;
        }
        let s = self.without_optional_params(s, c).unwrap_or(s);
        self.relate(s, c, &mut Slots::default())
    }

    /// Function type `s` (or a function with members') with the parameters function type `c` lists,
    /// when it has more and a call may leave those out (`(x: number, y?: string) => …` for a `(x:
    /// number) => …`).
    fn without_optional_params(&mut self, s: TyId, c: TyId) -> Option<TyId> {
        let s = self.call_type(s).unwrap_or(s);
        let (TyKind::FnPtr { params: want, .. }, TyKind::FnPtr { params, .. }) =
            (self.ty.kind(c), self.ty.kind(s))
        else {
            return None;
        };
        let more = params.get(want.len()..).filter(|m| !m.is_empty())?;
        if !more.iter().all(|t| self.may_be_left_out(*t)) {
            return None;
        }
        let n = want.len();
        let mut kind = self.ty.kind(s).clone();
        if let TyKind::FnPtr { params, .. } = &mut kind {
            params.truncate(n);
        }
        Some(self.ty.intern(kind))
    }

    /// May a call leave out a parameter of type `t`? An optional one's type has `undefined`, as that of
    /// a required one written so, which a function type doesn't tell apart.
    fn may_be_left_out(&self, t: TyId) -> bool {
        self.ty.nothing_of(t).is_some_and(|n| n.has_undefined())
    }

    /// Is `p` an `infer` placeholder or a wildcard (which take `null` and `undefined` too)?
    fn binds_nothing(&self, p: TyId) -> bool {
        matches!(*self.ty.kind(p), TyKind::Param(i) if i >= UNKNOWN)
    }

    /// Parameters relate contravariantly (`--strict`'s strictFunctionTypes): the pattern's
    /// parameter `p` must be assignable to the subject's `s`. What an `infer X` in the pattern's
    /// parameter finds is a contravariant candidate.
    fn relate_param(&mut self, s: TyId, p: TyId, slots: &mut Slots) -> bool {
        // A pattern's `any` parameter, or `any` / `unknown` rest element, takes any argument.
        let any = |cx: &Self, t: TyId| {
            matches!(cx.dynamic(t), Some(Dynamic::Any))
                || matches!(*cx.ty.kind(t), TyKind::Param(WILDCARD))
        };
        let top = |cx: &Self, t: TyId| {
            any(cx, t)
                || matches!(cx.dynamic(t), Some(Dynamic::Unknown))
                || matches!(*cx.ty.kind(t), TyKind::Param(UNKNOWN))
        };
        if any(self, p) || self.ty.array_elem(p).is_some_and(|e| top(self, e)) {
            return true;
        }
        if self.has_infer(p) {
            slots.flipped = !slots.flipped;
            let ok = self.relate(s, p, slots);
            slots.flipped = !slots.flipped;
            ok
        } else {
            let mut within = Slots {
                types_only: slots.types_only,
                ..Slots::default()
            };
            self.relate(p, s, &mut within)
        }
    }

    /// The parameters `sp` of a function type without a rest parameter against a pattern's
    /// `pp` ending in one (`(...args: any[]) => any`, `(e: E, ...args: infer A) => void`): the
    /// subject's parameters from the rest parameter's position on are its elements, or the
    /// tuple an `infer` there finds (TypeScript's `Parameters<F>`).
    fn relate_to_rest(&mut self, sp: &[TyId], pp: &[TyId], slots: &mut Slots) -> bool {
        let Some((&last, fixed)) = pp.split_last() else {
            return false;
        };
        let (head, tail) = sp.split_at(fixed.len().min(sp.len()));
        if !head
            .iter()
            .zip(fixed)
            .all(|(x, y)| self.relate_param(*x, *y, slots))
        {
            return false;
        }
        if self.has_infer(last) {
            let tail = self.ty.intern(TyKind::Tuple(tail.to_vec()));
            return self.relate_param(tail, last, slots);
        }
        match self.ty.array_elem(last) {
            Some(e) => tail.iter().all(|x| self.relate_param(*x, e, slots)),
            None => false,
        }
    }

    /// Does `t` hold an `infer` placeholder?
    /// The parameters `sp` of a function type ending in a rest parameter against a pattern's
    /// `pp` (ending in one when `p_rest`): the subject takes any number of arguments from its
    /// rest parameter's position on, each an element of its rest array. A pattern rest parameter
    /// that is an `infer` (`(...a: infer A) => R`) finds the subject's rest array when the
    /// subject has no other parameters past the pattern's fixed ones; with them it would be a
    /// variadic tuple, which Velt doesn't have.
    fn relate_from_rest(
        &mut self,
        sp: &[TyId],
        pp: &[TyId],
        p_rest: bool,
        slots: &mut Slots,
    ) -> bool {
        let Some((&s_last, s_fixed)) = sp.split_last() else {
            return false;
        };
        let Some(s_elem) = self.ty.array_elem(s_last) else {
            return false;
        };
        let (p_fixed, p_last) = match (p_rest, pp.split_last()) {
            (true, Some((&last, fixed))) => (fixed, Some(last)),
            _ => (pp, None),
        };
        // A rest array permits extra arguments but does not make the fixed
        // parameters before it optional.
        if slots.types_only
            && !p_rest
            && s_fixed
                .iter()
                .skip(pp.len())
                .any(|&t| !self.may_be_left_out(t))
        {
            return false;
        }
        // Each pattern fixed parameter against the subject's at its position, or its element.
        for (i, &y) in p_fixed.iter().enumerate() {
            let x = s_fixed.get(i).copied().unwrap_or(s_elem);
            if !self.relate_param(x, y, slots) {
                return false;
            }
        }
        let Some(p_last) = p_last else {
            return true;
        };
        let extra = s_fixed.get(p_fixed.len()..).unwrap_or_default();
        if self.has_infer(p_last) {
            return extra.is_empty() && self.relate_param(s_last, p_last, slots);
        }
        let Some(p_elem) = self.ty.array_elem(p_last) else {
            return false;
        };
        extra.iter().all(|x| self.relate_param(*x, p_elem, slots))
            && self.relate_param(s_last, p_last, slots)
    }

    fn has_infer(&self, t: TyId) -> bool {
        let mut ps = vec![];
        crate::types::collect_params(&self.ty, t, &mut ps);
        ps.iter().any(|p| *p >= INFER_BASE)
    }

    /// What each `infer X` found: its covariant candidates' union, else its contravariant
    /// candidates' intersection (`string & number` is `never`); `None` for nothing. `Err` after
    /// an error (reported at `span`).
    pub(super) fn finish_slots(
        &mut self,
        slots: Slots,
        module: usize,
        span: Span,
    ) -> Result<Vec<Option<TyId>>, ()> {
        let mut out = vec![];
        for (co, contra) in slots.co.into_iter().zip(slots.contra) {
            if co.is_some() || contra.is_empty() {
                out.push(co);
                continue;
            }
            let mut acc = contra[0];
            for &b in &contra[1..] {
                acc = match self.meet(acc, b, module, 0) {
                    Ok(m) => m,
                    Err(_) if !self.is_object_type(acc) && !self.is_object_type(b) => self.ty.never,
                    Err(why) => {
                        self.err(
                            format!("`infer` found object types with no value in common ({why}); their intersection is not supported yet (#934)"),
                            span,
                        );
                        return Err(());
                    }
                };
            }
            out.push(Some(acc));
        }
        Ok(out)
    }

    /// An anonymous object type or a field-only interface's: related structurally.
    fn is_structural_object(&self, d: crate::hir::DefId) -> bool {
        self.adt(d)
            .is_some_and(|a| a.kind == AdtKind::Anon || self.field_only_of.contains_key(&d))
    }

    /// `s` has every field object type `p` requires, each assignable to `p`'s. The empty
    /// object type (`{}`) takes any value but `null` and `undefined` (related before).
    fn relate_fields(&mut self, s: TyId, p: TyId, slots: &mut Slots) -> bool {
        let Some(pf) = self.plain_fields(p) else {
            return false;
        };
        if pf.is_empty() {
            return true;
        }
        let Some(mut sf) = self.relatable_fields(s) else {
            return false;
        };
        // At a value conversion a method isn't a stored field. A conditional type
        // only asks for its signature. Look up just the names in the pattern.
        if slots.types_only {
            if let Some((d, args)) = self.class_of(s) {
                for f in &pf {
                    if sf.iter().any(|g| g.name == f.name) {
                        continue;
                    }
                    let ty = if !self.bodies_ok {
                        // This answer must not be cached for a later use of the alias.
                        self.type_level.expanded.unsettled += 1;
                        if self.sigq.sig_fill {
                            // Collect the free function again after all methods are known.
                            self.sigq.sig_deferred = true;
                            return false;
                        }
                        self.written_member(s, d, &args, f)
                    } else {
                        crate::collect::lookup_method(self, d, &args, &f.name)
                            .and_then(|m| self.conditional_method(s, m))
                    };
                    if let Some(ty) = ty {
                        sf.push(ShapeField::plain(&f.name, ty));
                    }
                }
                if sf.is_empty()
                    && pf.iter().all(|f| f.optional)
                    && self
                        .nearest_class(d, |_, a| {
                            a.methods.iter().any(|m| !m.is_static).then_some(())
                        })
                        .is_some()
                {
                    return false;
                }
            }
        }
        // A weak type (all fields optional) takes only a source with no properties or one that
        // shares a property with it (TypeScript's weak type detection).
        if pf.iter().all(|f| f.optional)
            && !sf.is_empty()
            && !sf.iter().any(|g| pf.iter().any(|f| f.name == g.name))
        {
            return false;
        }
        if slots.relating.contains(&(s, p)) {
            return true;
        }
        slots.relating.push((s, p));
        let ok = self.relate_field_types(&pf, &sf, slots);
        slots.relating.pop();
        ok
    }

    /// Fields and method signatures are collected before the class's method
    /// table exists. At these sites use the written types, as for `typeof f`.
    fn written_member(
        &mut self,
        s: TyId,
        d: crate::hir::DefId,
        args: &[TyId],
        field: &ShapeField,
    ) -> Option<TyId> {
        let name = &field.name;
        for (owner, args) in crate::dispatch::class_chain(self, d, args.to_vec()) {
            let a = self.adt(owner)?;
            let Some(m) = a
                .decl
                .get()?
                .methods
                .iter()
                .find(|m| !m.is_static && !m.is_setter && m.decl.sig.name.name == *name)
            else {
                continue;
            };
            let sig = &m.decl.sig;
            if m.is_private
                || m.is_protected
                || !sig.generics.is_empty()
                || self
                    .sigq
                    .filling_sigs
                    .iter()
                    .any(|(c, n)| *c == owner && n == name)
            {
                return None;
            }
            let mut env = crate::resolve::TyEnv::new(a.module, &a.generics.names);
            env.this_ty = Some(s);
            // No body can be checked here. A void pattern discards the result anyway.
            let discard = !m.is_getter
                && matches!(self.ty.kind(field.ty), TyKind::FnPtr { ret, .. } if *ret == self.ty.unit);
            if sig.ret.is_none() && !discard {
                return None;
            }
            self.sigq.filling_sigs.push((owner, name.to_owned()));
            let ret = match &sig.ret {
                Some(t) => self.resolve_type(t, &env),
                None => self.ty.unit,
            };
            let ty = if m.is_getter {
                ret
            } else {
                let params = sig
                    .params
                    .iter()
                    .map(|p| {
                        let t = self.resolve_type(&p.ty, &env);
                        if p.default.is_some() && !p.rest {
                            self.union_with(&[t], Some(Nothing::Undefined), p.span)
                        } else {
                            t
                        }
                    })
                    .collect();
                self.ty.intern(TyKind::FnPtr {
                    params,
                    ret,
                    throws: self.ty.never,
                    rest: sig.params.last().is_some_and(|p| p.rest),
                })
            };
            self.sigq.filling_sigs.pop();
            return Some(self.subst(ty, &args));
        }
        None
    }

    /// The public member read on `s`, with the declaring class's arguments
    /// (which can differ from `s`'s for an inherited method). A getter gives
    /// the property its result type, not its own function type.
    fn conditional_method(&mut self, s: TyId, m: crate::collect::Found) -> Option<TyId> {
        let d = m.def();
        let f = self.fn_info(d);
        if m.is_static() || f.is_private || self.protected_fn(d).is_some() {
            return None;
        }
        let (getter, rest, n, at) = (f.is_getter, f.rest, f.generics.len(), f.name_span);
        let params: Vec<_> = f
            .params
            .iter()
            .map(|p| (p.ty, self.sigq.defaulted_params.contains(&p.span)))
            .collect();
        let this = f.returns_this();
        let ret = match f.ret_source {
            crate::defs::RetSource::Known => f.ret,
            _ => crate::body::returns::ret_of(self, d, at),
        };
        let mut args = m.owner_args();
        if args.len() < n {
            args.extend_from_slice(&self.erased_type_args(d)[args.len()..]);
        }
        let ret = if this { s } else { self.subst(ret, &args) };
        if getter {
            return Some(ret);
        }
        let params = params
            .into_iter()
            .map(|(t, default)| {
                let t = self.subst(t, &args);
                if default {
                    self.union_with(&[t], Some(Nothing::Undefined), at)
                } else {
                    t
                }
            })
            .collect();
        Some(self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: self.ty.never,
            rest,
        }))
    }

    /// Each of `p`'s fields `pf` against the source's `sf` ([`Self::relate_fields`]).
    fn relate_field_types(
        &mut self,
        pf: &[ShapeField],
        sf: &[ShapeField],
        slots: &mut Slots,
    ) -> bool {
        for f in pf {
            match sf.iter().find(|g| g.name == f.name) {
                // An optional field does not fill a required one, even one that takes
                // `undefined`; an optional one takes `undefined` (no exactOptionalPropertyTypes).
                Some(g) if g.optional && !f.optional => return false,
                Some(g) => {
                    let pt = match f.optional {
                        true => self.union_with(&[f.ty], Some(Nothing::Undefined), Span::DUMMY),
                        false => f.ty,
                    };
                    if !self.relate(g.ty, pt, slots) {
                        return false;
                    }
                }
                None if f.optional => {}
                None => return false,
            }
        }
        true
    }

    /// The fields `s` has as an object type: an object type's or class's, or a record's with
    /// literal keys (each required).
    pub(crate) fn relatable_fields(&mut self, s: TyId) -> Option<Vec<ShapeField>> {
        if let Some((k, v)) = self.record_type_args(s) {
            let keys = self.record_key_names(k)?;
            return Some(
                keys.into_iter()
                    .map(|name| ShapeField {
                        name,
                        ty: v,
                        readonly: false,
                        optional: false,
                    })
                    .collect(),
            );
        }
        self.plain_fields(s)
    }

    /// `s` against `Record<K, V>`: a closed record's keys are required fields of type `V`; an
    /// open one (`Record<string, V>`) takes an object type whose fields are all `V`s.
    fn relate_to_record(&mut self, s: TyId, p: TyId, slots: &mut Slots) -> bool {
        let Some((k, v)) = self.record_type_args(p) else {
            return false;
        };
        // Two records relate as TypeScript relates two instances of one alias: by their type
        // arguments first (the key contravariantly, the value covariantly), else structurally
        // (a closed record as its fields; an open one has no property a closed one requires).
        if let Some((sk, sv)) = self.record_type_args(s) {
            let saved = slots.clone();
            if self.relate(k, sk, &mut Slots::default()) && self.relate(sv, v, slots) {
                return true;
            }
            *slots = saved;
            if self.record_key_names(sk).is_none() {
                return false;
            }
        }
        let Some(sf) = self.relatable_fields(s) else {
            return false;
        };
        match self.record_key_names(k) {
            Some(keys) => keys.iter().all(|key| {
                sf.iter()
                    .find(|g| g.name == *key)
                    .is_some_and(|g| !g.optional && self.relate(g.ty, v, slots))
            }),
            None if *self.ty.kind(k) == TyKind::Str => {
                sf.iter().all(|g| self.relate(g.ty, v, slots))
            }
            None => false,
        }
    }

    /// The public fields of object type `t` (anonymous, a field-only interface, a class or a
    /// struct), without reporting anything when `t` has none.
    pub(crate) fn plain_fields(&mut self, t: TyId) -> Option<Vec<ShapeField>> {
        let TyKind::Adt(d, args) = self.ty.kind(t).clone() else {
            return None;
        };
        self.adt(d)?;
        let fields = self.fields_now(d).ok()?;
        Some(
            fields
                .into_iter()
                .filter(|(_, public)| *public)
                .map(|(f, _)| ShapeField {
                    ty: self.subst(f.ty, &args),
                    ..f
                })
                .collect(),
        )
    }
}

/// The value of a number literal (`1` and `1.0` are the same literal type in TypeScript).
pub(super) fn num_value(v: &LitValue) -> Option<f64> {
    match v {
        LitValue::Int(_, i) => Some(*i as f64),
        LitValue::Float(_, bits) => Some(f64::from_bits(*bits)),
        _ => None,
    }
}
