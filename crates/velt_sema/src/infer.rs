//! Type-argument inference: match a generic signature type (whose `Param(i)` are the callee's
//! type parameters, "slots") against the type of an argument / the expected type.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::defs::Bound;
use crate::hir::{DefId, ImplDef, TyId, TyKind, TyOp};

mod ext_exists;
mod ext_impls;
mod unions;
mod walk;

pub(crate) use ext_exists::ExistsKey;
pub(crate) use walk::MatchWalk;

/// Is an expected type being matched ([`Ctx::match_context`])?
#[derive(Clone, Default)]
pub(crate) enum Matching {
    #[default]
    No,
    /// One, with the members of a union given to its type parameters in their order. The parameters
    /// that may hold `null` or `undefined` too, and their type then ([`Ctx::beside_nothing`]).
    Context(Vec<(u32, TyId)>),
    /// One, leaving those type parameters open ([`Ctx::untold_slots`]): those left so far.
    Untold(UntoldSlots),
}

/// Type parameters (by index) that an expected type doesn't tell apart, each with the types one of
/// which it is ([`Ctx::untold_slots`]).
pub(crate) type UntoldSlots = Vec<(u32, Vec<TyId>)>;

/// A found impl: its index, the interface arguments and the type it is for (`Ctx::find_impl`).
pub(crate) type FoundImpl = (u32, Vec<TyId>, TyId);

impl Ctx<'_> {
    /// [`match_ty`](Self::match_ty) against an expected type whose error types are unknown
    /// ([`without_error_types`](crate::types::Types::without_error_types)): a slot may then be a
    /// type that is unknown only in its error types (`T` = `(x: i32) => i32 throws ?` for
    /// `const f: (x: i32) => i32 = id((x) => x + 1)`), so a closure argument of type `T` is
    /// checked against it and infers its own error type, as in TS. Gives the slots that may hold
    /// nothing too, with their type then (`Matching::Context`).
    pub fn match_context(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> Vec<(u32, TyId)> {
        self.matching_context = Matching::Context(vec![]);
        self.match_ty(pat, actual, slots);
        self.match_through_impl(pat, actual, slots);
        match std::mem::take(&mut self.matching_context) {
            Matching::Context(wider) => wider,
            _ => vec![],
        }
    }

    /// [`Self::match_context`], but where nothing says which of `A` and `B` in an `A | B` is which
    /// member of a union they stay open (`leave_open`): those, each with the types one of which it is.
    pub fn untold_slots(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> UntoldSlots {
        self.matching_context = Matching::Untold(vec![]);
        self.match_ty(pat, actual, slots);
        self.match_through_impl(pat, actual, slots);
        match std::mem::take(&mut self.matching_context) {
            Matching::Untold(open) => open,
            _ => vec![],
        }
    }

    /// A class instance where an interface it implements is expected (`new Set()` as an
    /// `Iterable<number>`): the implementation's interface arguments, in the class's, match
    /// the expected ones.
    pub fn match_through_impl(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) {
        let (TyKind::Adt(..), TyKind::Dyn(iface, want)) =
            (self.ty.kind(pat).clone(), self.ty.kind(actual).clone())
        else {
            return;
        };
        if self.class_of(pat).is_none() || self.dynamic(actual).is_some() {
            return;
        }
        if let Some((_, have, _)) = self.find_impl(pat, iface) {
            for (h, w) in have.iter().zip(&want) {
                self.match_ty(*h, *w, slots);
            }
        }
    }

    /// May context `actual` be a slot's, though a part of it is unknown? One whose error types
    /// only are, and a tuple of which a call around this one is still inferring the elements
    /// (`new Map(pairs.map(([k, v]) => [k, v]))` expects a `[K, V][]`): an arrow's array literal
    /// is a tuple by it.
    fn context_slot_ok(&self, actual: TyId) -> bool {
        let shape = || matches!(self.ty.kind(actual), TyKind::Tuple(_));
        !matches!(self.matching_context, Matching::No)
            && (shape() || !self.ty.has_error_outside_error_types(actual))
    }

    /// One pair of a [`match_ty`](Self::match_ty), by the kinds of the two types.
    fn match_pair(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) -> bool {
        if self.ty.is_bottom(actual) {
            return true;
        }
        let pk = self.ty.kind(pat).clone();
        let ak = self.ty.kind(actual).clone();
        match (pk, ak) {
            (TyKind::Param(i), _) if (i as usize) < slots.len() => match slots[i as usize] {
                None => {
                    if !self.ty.has_error(actual) || self.context_slot_ok(actual) {
                        slots[i as usize] = Some(actual);
                    }
                    true
                }
                Some(t) => t == actual,
            },
            (TyKind::Adt(d, ps), TyKind::Adt(d2, as_)) if d == d2 => {
                self.match_all(&ps, &as_, slots)
            }
            // Two brands of one primitive: through their object parts (`InjectionToken<T>`).
            (TyKind::Adt(d, _), TyKind::Adt(..))
                if self.generic_brands.contains(&d)
                    && self.brand_base(pat).is_some()
                    && self.brand_base(pat) == self.brand_base(actual) =>
            {
                match (self.brand_tag(pat), self.brand_tag(actual)) {
                    (Some(p), Some(a)) => self.match_ty(p, a, slots),
                    _ => false,
                }
            }
            (TyKind::Adt(..), _) if self.union_def(pat).is_some() => {
                self.match_inside(pat, actual, |cx| cx.match_union_member(pat, actual, slots))
            }
            (TyKind::Adt(d, ps), TyKind::Adt(d2, as_)) if self.same_anon_shape(d, d2) => {
                // Two anonymous defs of one shape (`{ v: T0; n: i64 }` and `{ v: string; n: i64 }`,
                // crate::anon): match field by field.
                let pf: Vec<TyId> = self.anon_field_tys(d);
                let af: Vec<TyId> = self.anon_field_tys(d2);
                let pf: Vec<TyId> = pf.iter().map(|t| self.subst(*t, &ps)).collect();
                let af: Vec<TyId> = af.iter().map(|t| self.subst(*t, &as_)).collect();
                self.match_inside(pat, actual, |cx| cx.match_all(&pf, &af, slots))
            }
            // A record view (an interface with named members next to its index signature) is
            // its record: `HeadMeta` against `Record<string, V>` binds `V` (#3091).
            (TyKind::Adt(..), TyKind::Adt(..)) => {
                match self
                    .base_of(actual)
                    .or_else(|| self.record_view(actual).map(|v| v.0))
                {
                    Some(b) => self.match_ty(pat, b, slots),
                    None => false,
                }
            }
            (TyKind::Dyn(d, ps), TyKind::Dyn(d2, as_)) if d == d2 => {
                self.match_iface_args(&ps, &as_, slots)
            }
            (TyKind::Dyn(d, ps), _) => match self.impl_args(actual, d) {
                Some(as_) => self.match_iface_args(&ps, &as_, slots),
                None => false,
            },
            (TyKind::Option(p, n), TyKind::Option(a, m)) => {
                let a = self.beside_nothing((p, n), (a, m));
                self.match_ty(p, a, slots)
            }
            (TyKind::Array(p), TyKind::Array(a))
            | (TyKind::Shared(p), TyKind::Shared(a))
            | (TyKind::Ptr(p), TyKind::Ptr(a)) => self.match_ty(p, a, slots),
            (TyKind::Promise(p, pe), TyKind::Promise(a, ae)) => {
                let x = self.match_ty(p, a, slots);
                self.match_error(pe, ae, slots) && x
            }
            (TyKind::Option(p, _), _) => self.match_ty(p, actual, slots),
            (TyKind::Result(p1, p2), TyKind::Result(a1, a2))
            | (TyKind::Map(p1, p2), TyKind::Map(a1, a2)) => {
                let x = self.match_ty(p1, a1, slots);
                self.match_ty(p2, a2, slots) && x
            }
            (TyKind::Tuple(ps), TyKind::Tuple(as_)) => self.match_all(&ps, &as_, slots),
            (TyKind::Op(TyOp::Intersect, ps), TyKind::Op(TyOp::Intersect, as_))
                if ps.len() == as_.len() =>
            {
                self.match_all(&ps, &as_, slots)
            }
            (TyKind::Op(TyOp::Intersect, parts), _) => {
                self.match_intersection(&parts, actual, slots)
            }
            (TyKind::Op(TyOp::TupleRest(_), _), _) => self.match_tuple_rest(pat, actual, slots),
            (TyKind::FnPtr { rest: true, .. }, TyKind::FnPtr { rest: false, .. })
                if self.rest_tuple_matches(pat, actual) =>
            {
                self.match_rest_tuple(pat, actual, slots)
            }
            (
                TyKind::FnPtr {
                    params: pp,
                    ret: pr,
                    throws: pt,
                    ..
                },
                TyKind::FnPtr {
                    params: ap,
                    ret: ar,
                    throws: at,
                    ..
                },
            ) => {
                let x = self.match_all(&pp, &ap, slots);
                let y = self.match_error(pt, at, slots);
                self.match_ty(pr, ar, slots) && x && y
            }
            _ => pat == actual,
        }
    }

    /// A deferred intersection `T & { … }` against an object type (#350). The object parts' fields
    /// match the argument's fields of the same names first (`$set: (v: T) => void` of
    /// `Signal<T>` against a `Signal<{ n: number }>` binds `T = { n: number }`); a type parameter
    /// part still unbound then takes the whole argument, as TypeScript infers it from an object
    /// literal (`T = { a: number; id: string }` for `{ a: 1, id: "x" }` against
    /// `T & { id: string }`), or, for an argument whose type an intersection made, the
    /// intersection of its parts that are not parts of the pattern (`T = A` for an
    /// `A & { id: string }`, as TypeScript infers it).
    fn match_intersection(
        &mut self,
        parts: &[TyId],
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        // `Signal<T & object>`: the nested intersection's parts are parts of this one, and an
        // `object` part binds nothing.
        let mut flat = vec![];
        for &p in parts {
            match self.ty.kind(p) {
                TyKind::Op(TyOp::Intersect, ps) => flat.extend(ps.iter().copied()),
                _ => flat.push(p),
            }
        }
        let all = flat.len();
        flat.retain(|&p| self.dynamic(p) != Some(crate::any::Dynamic::Object));
        // `T & object` against a class instance, an array or a `Map`: `T` is the argument, as
        // TypeScript infers it.
        if let [p] = flat[..] {
            if let TyKind::Param(i) = *self.ty.kind(p) {
                let i = i as usize;
                if flat.len() < all
                    && !self.is_object_type(actual)
                    && self.is_object_ty(actual)
                    && !self.ty.has_error(actual)
                {
                    if i < slots.len() && slots[i].is_none() {
                        slots[i] = Some(actual);
                    }
                    return i >= slots.len() || slots[i] == Some(actual);
                }
            }
        }
        if let Some((ifaces, object)) = self.meet_parts(actual) {
            return self.match_iface_intersection(&flat, ifaces, object, slots);
        }
        // A brand (`Brand<string>` against `T & { __b?: true }`) gives `T` its primitive, and a
        // class instance (`new C()` against `T & { id?: string }`) the class, as TypeScript
        // infers them.
        // A brand's tag gives the pattern's object parts their fields (`InjectionToken<T>`,
        // `symbol & { __type?: T }`, against `symbol & { __type?: number }` binds `T = number`).
        if let Some(tag) = self.brand_tag(actual) {
            let have = self.public_fields(tag);
            self.match_part_fields(&flat, &have, slots);
        }
        let whole = match self.brand_base(actual) {
            Some(base) => Some(base),
            None if self.class_of(actual).is_some() && !self.ty.has_error(actual) => Some(actual),
            None => None,
        };
        if let Some(w) = whole {
            let params: Vec<usize> = flat
                .iter()
                .filter_map(|&p| match self.ty.kind(p) {
                    TyKind::Param(i) => Some(*i as usize),
                    _ => None,
                })
                .collect();
            match params[..] {
                [i] => {
                    if i < slots.len() && slots[i].is_none() {
                        slots[i] = Some(w);
                    }
                    return i >= slots.len() || slots[i] == Some(w);
                }
                // No type parameter part: the brand matched through its tag.
                [] if self.brand_tag(actual).is_some() => return true,
                _ => {}
            }
        }
        if !self.is_object_type(actual) {
            return false;
        }
        let parts = &flat[..];
        let fields = self.public_fields(actual);
        let ok = self.match_part_fields(parts, &fields, slots);
        for &p in parts {
            if let TyKind::Param(i) = self.ty.kind(p) {
                let i = *i as usize;
                if i < slots.len() && slots[i].is_none() && !self.ty.has_error(actual) {
                    slots[i] = Some(self.unmatched_parts(parts, actual));
                }
            }
        }
        ok
    }

    /// A deferred intersection's `parts` against an interface made of an intersection
    /// (`crate::synth_ifaces`) of the interface values `ifaces` and the object type `object`:
    /// the object parts' fields match its object part's, and a type parameter part takes
    /// the rest (`T = Named` for a `Named & { $set }` against `T & { $set }`).
    fn match_iface_intersection(
        &mut self,
        parts: &[TyId],
        ifaces: Vec<TyId>,
        object: Option<TyId>,
        slots: &mut [Option<TyId>],
    ) -> bool {
        let fields = object.map_or(vec![], |o| self.public_fields(o));
        let mut ok = true;
        let mut covered: Vec<String> = vec![];
        for &p in parts {
            if !self.is_object_type(p) {
                continue;
            }
            for f in self.public_fields(p) {
                if let Some(a) = fields.iter().find(|a| a.name == f.name) {
                    let from = self.inferred_from(&f, a);
                    ok &= self.match_ty(f.ty, from, slots);
                    covered.push(f.name);
                }
            }
        }
        let mut rest: Vec<TyId> = ifaces.into_iter().filter(|i| !parts.contains(i)).collect();
        let left: Vec<_> = fields
            .into_iter()
            .filter(|f| !covered.contains(&f.name))
            .collect();
        if !left.is_empty() {
            rest.push(self.anon_type_with(&left, 0));
        }
        let Some((&first, others)) = rest.split_first() else {
            return ok;
        };
        let mut acc = first;
        for &o in others {
            match self.meet(acc, o, 0, 0) {
                Ok(m) => acc = m,
                Err(_) => return false,
            }
        }
        for &p in parts {
            if let TyKind::Param(i) = self.ty.kind(p) {
                let i = *i as usize;
                if i < slots.len() && slots[i].is_none() {
                    slots[i] = Some(acc);
                }
            }
        }
        ok
    }

    /// `actual` without the parts of the intersection that made it which are parts of the
    /// pattern `parts` too; `actual` when no intersection made it, or nothing is left.
    fn unmatched_parts(&mut self, parts: &[TyId], actual: TyId) -> TyId {
        let Some(declared) = self.type_level.intersection_parts.get(&actual).cloned() else {
            return actual;
        };
        let all = declared.len();
        let rest: Vec<TyId> = declared
            .into_iter()
            .filter(|&q| !parts.iter().any(|&p| self.same_object(p, q)))
            .collect();
        // No part of the pattern is a part of the argument (or every one is): the whole argument.
        let Some((&first, others)) = rest.split_first().filter(|_| rest.len() < all) else {
            return actual;
        };
        let mut acc = first;
        for &o in others {
            match self.meet(acc, o, 0, 0) {
                Ok(m) => acc = m,
                Err(_) => return actual,
            }
        }
        acc
    }

    /// Are `a` and `b` one object type by structure: the same type, or object types (an
    /// interface's or written out) with the same fields, each of the same type and optionality?
    fn same_object(&mut self, a: TyId, b: TyId) -> bool {
        if a == b {
            return true;
        }
        if !self.is_object_type(a) || !self.is_object_type(b) {
            return false;
        }
        let (fa, fb) = (self.public_fields(a), self.public_fields(b));
        fa.len() == fb.len()
            && fa.iter().all(|f| {
                fb.iter()
                    .any(|g| g.name == f.name && g.ty == f.ty && g.optional == f.optional)
            })
    }

    /// An error type (`throws` of a function type, rejection of a promise): unlike other
    /// positions, `never` binds a parameter (the function does not throw).
    pub(crate) fn match_error(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) -> bool {
        match self.error_param(pat) {
            Some(i) if actual == self.ty.never && (i as usize) < slots.len() => {
                match slots[i as usize] {
                    None => {
                        slots[i as usize] = Some(actual);
                        true
                    }
                    Some(t) => t == actual,
                }
            }
            Some(i) if slots.get(i as usize) == Some(&None) && self.only_vars_of(pat, actual) => {
                slots[i as usize] = Some(self.ty.never);
                true
            }
            _ => self.match_ty(pat, actual, slots),
        }
    }

    /// Is `actual` one of the error-set variables of the error set `pat`, or several of them?
    /// `E | V` at `E = never` is `V` ([`Self::canon_union`]), so nothing is left for `E`.
    fn only_vars_of(&mut self, pat: TyId, actual: TyId) -> bool {
        let Some(of) = self.union_members(pat) else {
            return false;
        };
        let given = self.union_members(actual).unwrap_or_else(|| vec![actual]);
        (given.into_iter()).all(|m| self.err_var(m).is_some() && of.contains(&m))
    }

    /// The type parameter an error type is: `E` itself, or an error set of `E` and error-set
    /// variables, as a function type written without `throws` outside std makes of it
    /// (`(props: P) => Promise<T, E>` in a package's signature, #2259).
    pub(crate) fn error_param(&mut self, pat: TyId) -> Option<u32> {
        if let TyKind::Param(i) = self.ty.kind(pat) {
            return Some(*i);
        }
        // Its other members are error-set variables (`throws::vars`), which a function that
        // throws nothing leaves empty.
        let mut param = None;
        for m in self.union_members(pat)? {
            match self.ty.kind(m) {
                TyKind::Param(i) if param.is_none() => param = Some(*i),
                _ if self.err_var(m).is_some() => {}
                _ => return None,
            }
        }
        param
    }

    /// Interface arguments: an argument may be an error type (`E` of `Iterable<T, E>`), so
    /// `never` binds a parameter there, as in [`Self::match_error`].
    fn match_iface_args(&mut self, ps: &[TyId], as_: &[TyId], slots: &mut [Option<TyId>]) -> bool {
        if ps.len() != as_.len() {
            return false;
        }
        let mut ok = true;
        for (p, a) in ps.iter().zip(as_) {
            ok &= self.match_error(*p, *a, slots);
        }
        ok
    }

    pub(crate) fn match_all(
        &mut self,
        ps: &[TyId],
        as_: &[TyId],
        slots: &mut [Option<TyId>],
    ) -> bool {
        if ps.len() != as_.len() {
            return false;
        }
        let mut ok = true;
        for (p, a) in ps.iter().zip(as_) {
            ok &= self.match_ty(*p, *a, slots);
        }
        ok
    }

    /// Interface args with which `ty` (or a base class of it) implements `iface`.
    pub fn impl_args(&mut self, ty: TyId, iface: crate::hir::DefId) -> Option<Vec<TyId>> {
        // A read-only array implements what its array does (#5960).
        let ty = self.ty.mutable_twin(ty);
        self.find_impl(ty, iface).map(|(_, args, _)| args)
    }

    /// `(impl index, interface args, implementing type)` for `ty` or its nearest base class.
    pub fn find_impl(
        &mut self,
        ty: TyId,
        iface: crate::hir::DefId,
    ) -> Option<(u32, Vec<TyId>, TyId)> {
        match self.dynamic_takes(iface, ty) {
            Some(true) => return self.any_impl().map(|i| (i, vec![], ty)),
            Some(false) => return None,
            None => {}
        }
        if let Some(found) = self.own_impl(ty, iface) {
            return Some(found);
        }
        if !self.ext_impls.is_empty() {
            if let Some(found) = self.find_ext_impl(ty, iface) {
                return Some(found);
            }
        }
        if self.field_only.contains_key(&iface) {
            return self.field_only_impl(ty, iface);
        }
        self.synth_impl(ty, iface)
    }

    /// The impl of `iface` declared for `ty` or its nearest base class implementing it (not an
    /// `extend … implements` block's, infer/ext_impls.rs).
    pub(crate) fn own_impl(&mut self, ty: TyId, iface: DefId) -> Option<(u32, Vec<TyId>, TyId)> {
        self.impl_index.extend(&self.impls);
        let ext = !self.ext_impls.is_empty();
        let mut cur = Some(ty);
        let mut guard = 0;
        while let Some(t) = cur {
            // The first impl (in `impls` order) that fits wins: a non-generic impl fits exactly
            // its own type, so only generic impls before it need matching.
            let (exact, generic) = self.impl_index.candidates(iface, t);
            let exact = exact.filter(|e| !ext || !self.ext_impls.contains_key(e));
            for i in generic
                .into_iter()
                .take_while(|&i| exact.is_none_or(|e| i < e))
            {
                if ext && self.ext_impls.contains_key(&i) {
                    continue;
                }
                if let Some(found) = self.try_impl(i, t) {
                    return Some(found);
                }
            }
            if let Some(found) = exact.and_then(|e| self.try_impl(e, t)) {
                return Some(found);
            }
            guard += 1;
            cur = if guard > 64 { None } else { self.base_of(t) };
        }
        None
    }

    /// `(impl index, interface args, t)` if impl `i` is for type `t`.
    pub(crate) fn try_impl(&mut self, i: u32, t: TyId) -> Option<(u32, Vec<TyId>, TyId)> {
        let imp = &self.impls[i as usize];
        let (pat, n, iargs) = (imp.ty, imp.generics as usize, imp.iface_args.clone());
        let mut slots = vec![None; n];
        // `impl C<T, E>` binds its params to the type's own args, `never` included (`match_ty`
        // lets `never` match anything without binding: `Generator<i64, never>`).
        if let (TyKind::Adt(d, ps), TyKind::Adt(d2, as_)) =
            (self.ty.kind(pat).clone(), self.ty.kind(t).clone())
        {
            if d == d2 && ps.len() == as_.len() {
                for (p, a) in ps.iter().zip(&as_) {
                    if let TyKind::Param(i) = self.ty.kind(*p) {
                        if let Some(s @ None) = slots.get_mut(*i as usize) {
                            *s = Some(*a);
                        }
                    }
                }
            }
        }
        if !(self.match_ty(pat, t, &mut slots) && self.subst_known(pat, &slots) == t) {
            return None;
        }
        let args = slots
            .iter()
            .map(|s| s.unwrap_or(self.ty.error))
            .collect::<Vec<_>>();
        let iargs = iargs.iter().map(|a| self.subst(*a, &args)).collect();
        Some((i, iargs, t))
    }

    /// Every interface `b` extends (transitively), with `b`'s args substituted.
    pub fn iface_ancestors(&mut self, b: &Bound) -> Vec<Bound> {
        let parents = self
            .iface(b.iface)
            .map(|i| i.parents.clone())
            .unwrap_or_default();
        parents
            .into_iter()
            .map(|p| Bound {
                iface: p.iface,
                args: p.args.iter().map(|t| self.subst(*t, &b.args)).collect(),
            })
            .collect()
    }

    /// Does type `ty` satisfy bound `b`? `bounds` are the bounds of the generic params in scope
    /// (a `Param` satisfies its own declared bounds).
    pub fn satisfies(&mut self, ty: TyId, b: &Bound, bounds: &[Vec<Bound>]) -> bool {
        if self.ty.is_bottom(ty) {
            return true;
        }
        // The prelude's `AtomicValue` is the compiler's: the types an `Atomic` holds (a type
        // parameter only through its own bound, below).
        if Some(b.iface) == self.prelude_iface("AtomicValue")
            && !matches!(self.ty.kind(ty), TyKind::Param(_))
        {
            return matches!(
                self.ty.kind(ty),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Error
            ) || self.atomic_ref(ty);
        }
        // The prelude's `Numeric` is the compiler's too: the number types, whose values are
        // their bytes (a type parameter only through its own bound, below).
        if Some(b.iface) == self.prelude_iface("Numeric")
            && !matches!(self.ty.kind(ty), TyKind::Param(_))
        {
            return matches!(
                self.ty.kind(ty),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Error
            );
        }
        // The prelude's `Frozen`: a type `frozen_readable_in` takes (type parameters through their
        // own `Frozen` bounds).
        if Some(b.iface) == self.prelude_iface("Frozen")
            && !matches!(self.ty.kind(ty), TyKind::Param(_))
        {
            return self.frozen_readable_under(bounds, ty);
        }
        if let TyKind::Param(n) = self.ty.kind(ty) {
            let declared = bounds.get(*n as usize).cloned().unwrap_or_default();
            // Only a direct `T extends AtomicValue` (or `Frozen`, or `Numeric`): nothing else can
            // stand for the compiler's.
            let known = [
                self.prelude_iface("AtomicValue"),
                self.prelude_iface("Frozen"),
                self.prelude_iface("Numeric"),
            ];
            if known.contains(&Some(b.iface)) {
                return declared.contains(b);
            }
            if declared
                .iter()
                .any(|x| x == b || self.iface_ancestors(x).contains(b))
            {
                return true;
            }
            // Through a blanket `extend<T extends …> T implements I` whose bounds it has, or one
            // of its own bounds that asks for more (`synth_ifaces::implied`).
            return self
                .blanket_bounds(ty, bounds)
                .iter()
                .any(|x| x == b || self.iface_ancestors(x).contains(b))
                || self.bounds_imply(&declared, b);
        }
        if let TyKind::Dyn(d, args) = self.ty.kind(ty).clone() {
            // An interface value satisfies the interfaces its interface extends (#1368); a
            // generic method of the bound is called through its table's instantiations (#943).
            if self.extends_iface(
                &Bound {
                    iface: d,
                    args: args.clone(),
                },
                b,
            ) {
                return true;
            }
            // A literal with getters (its own interface) for a bound it has every member of,
            // a getter filling a field (`T extends { v: number }`), as in TypeScript.
            if self.literal_ifaces.contains(&d) && self.bound_upcast((d, &args), (b.iface, &b.args))
            {
                return true;
            }
        }
        if self.ext_impls.is_empty() {
            let own = self.impl_args(ty, b.iface);
            return own.is_some_and(|args| args == b.args) || self.converting_bound(ty, b);
        }
        // `extend` impls check their bounds in this scope (`fitting_impl`).
        let saved = std::mem::replace(&mut self.impl_scope, bounds.to_vec());
        let ok = self
            .impl_args(ty, b.iface)
            .is_some_and(|args| args == b.args);
        self.impl_scope = saved;
        ok || self.converting_bound(ty, b)
    }

    /// `frozen_readable_in` of `t` with the type parameters bounded by the prelude's `Frozen` in
    /// `bounds` taken as readable (checked where the generic is instantiated).
    pub(crate) fn frozen_readable_under(&mut self, bounds: &[Vec<Bound>], t: TyId) -> bool {
        let frozen = self.prelude_iface("Frozen");
        let params: Vec<u32> = (0..bounds.len() as u32)
            .filter(|&p| bounds[p as usize].iter().any(|x| Some(x.iface) == frozen))
            .collect();
        self.frozen_readable_in(t, &params, &mut rustc_hash::FxHashSet::default())
    }

    /// Does interface `b`, or one it extends, declare a generic method?
    pub(crate) fn has_generic_method(&mut self, b: &Bound) -> bool {
        let mut todo = vec![b.clone()];
        let mut seen = 0;
        while let Some(x) = todo.pop() {
            seen += 1;
            if seen > 64 {
                return true;
            }
            let generic = self
                .iface(x.iface)
                .is_some_and(|i| i.methods.iter().any(|m| m.generics.len() > 0));
            if generic {
                return true;
            }
            todo.extend(self.iface_ancestors(&x));
        }
        false
    }

    /// Does the interface `from` extend `to`, directly or through its parents (or is it `to`)?
    pub(crate) fn extends_iface(&mut self, from: &Bound, to: &Bound) -> bool {
        let mut todo = vec![from.clone()];
        let mut seen = 0;
        while let Some(x) = todo.pop() {
            if &x == to {
                return true;
            }
            seen += 1;
            if seen > 64 {
                return false;
            }
            todo.extend(self.iface_ancestors(&x));
        }
        false
    }
}

/// `Ctx::impls` by interface, so an impl lookup doesn't scan every impl of the program.
/// Impls are only ever appended; [`ImplIndex::extend`] catches up with new ones.
#[derive(Clone, Default)]
pub(crate) struct ImplIndex {
    indexed: usize,
    by_iface: FxHashMap<DefId, IfaceImpls>,
}

#[derive(Clone, Default)]
struct IfaceImpls {
    /// Non-generic impls: the type → its first impl (the only type such an impl fits).
    exact: FxHashMap<TyId, u32>,
    /// Generic impls, in order.
    generic: Vec<u32>,
}

impl ImplIndex {
    pub(crate) fn extend(&mut self, impls: &[ImplDef]) {
        for (i, imp) in impls.iter().enumerate().skip(self.indexed) {
            let e = self.by_iface.entry(imp.iface).or_default();
            if imp.generics == 0 {
                e.exact.entry(imp.ty).or_insert(i as u32);
            } else {
                e.generic.push(i as u32);
            }
        }
        self.indexed = impls.len();
    }

    /// The non-generic impl of `iface` for `t`, and every generic impl of `iface`.
    pub(crate) fn candidates(&self, iface: DefId, t: TyId) -> (Option<u32>, Vec<u32>) {
        match self.by_iface.get(&iface) {
            Some(e) => (e.exact.get(&t).copied(), e.generic.clone()),
            None => (None, vec![]),
        }
    }
}
