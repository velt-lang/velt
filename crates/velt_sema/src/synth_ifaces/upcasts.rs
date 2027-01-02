//! Conversions between interface values (`Upcast` of `Dyn(A)` to `Dyn(B)`) and the
//! implementations of synthesized interfaces for classes and structs (`crate::synth_ifaces`).

use rustc_hash::FxHashMap;

use super::{Form, Member};
use crate::collect::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::defs::ParamSig;
use crate::hir::{DefId, ImplDef, PassMode, TyId, TyKind};
use crate::iface_writes::SetterSrc;

impl Ctx<'_> {
    /// [`Self::iface_upcast`] for a type parameter's bound (`Ctx::satisfies`): the value keeps
    /// its own type, so the conversion is recorded for the tables only, not for the writes.
    pub(crate) fn bound_upcast(&mut self, have: (DefId, &[TyId]), want: (DefId, &[TyId])) -> bool {
        let pair = (have.0, want.0);
        let value = self.synth_ifaces.upcasts.contains(&pair)
            && !self.synth_ifaces.bound_upcasts.contains(&pair);
        if !self.iface_upcast(have, want) {
            return false;
        }
        if !value && !self.synth_ifaces.bound_upcasts.contains(&pair) {
            self.synth_ifaces.bound_upcasts.push(pair);
        }
        true
    }

    /// An `any` converted to interface `want<to>` (outside std) where the value may be an object
    /// made as an interface extending it (`T extends Shape` given a `Named`, or a `Both` seen as a
    /// `Shape` and cast to `Named`; #2788, #3073): each such interface (not generic) is recorded as
    /// converting to `want` for the tables ([`Self::bound_upcast`]), so every type implementing
    /// one implements `want` too, which the conversion finds (velt_vir `any_iface.rs`).
    pub(crate) fn note_extension_upcasts(&mut self, want: DefId, to: &[TyId]) {
        let std = self
            .iface(want)
            .is_none_or(|i| self.scopes[i.module].is_std);
        if std {
            return;
        }
        let extends = |cx: &Self, d: DefId| {
            let mut todo = vec![d];
            let mut steps = 0;
            while let Some(x) = todo.pop() {
                steps += 1;
                let Some(i) = cx.iface(x) else { continue };
                if steps > 256 {
                    return false;
                }
                for b in &i.parents {
                    if b.iface == want {
                        return true;
                    }
                    todo.push(b.iface);
                }
            }
            false
        };
        let found: Vec<DefId> = (0..self.info.len() as u32)
            .map(DefId)
            .filter(|&d| {
                self.iface(d)
                    .is_some_and(|i| i.generics.names.is_empty() && d != want)
                    && extends(self, d)
            })
            .collect();
        for d in found {
            self.bound_upcast((d, &[]), (want, to));
        }
    }

    /// May an interface value of `have<from>` be used as a `want<to>`: does it have every
    /// member of `want`, with the same type (module docs)? Records the conversion.
    pub(crate) fn iface_upcast(
        &mut self,
        (have, from): (DefId, &[TyId]),
        (want, to): (DefId, &[TyId]),
    ) -> bool {
        if have == want || !self.dom_related(have, want) {
            return false;
        }
        // A conversion back (`A` to `B` and `B` to `A`) makes each table hold the other
        // (lowering fills in a table's targets once the table is registered).
        let known = self.synth_ifaces.upcasts.contains(&(have, want));
        let ours = self.iface_members(have, from);
        let theirs = self.iface_members(want, to);
        let partial = self.partial_of(want).is_some();
        let fits = theirs.iter().all(|(n, m)| {
            ours.iter().any(|(o, x)| {
                o == n
                    && match (x, m) {
                        _ if partial => self.partial_member_fits(x, m),
                        // A mutable array gives a read-only one (`collect::readonly_sigs`), out
                        // of a field nothing writes.
                        (Member::Field(a, ra), Member::Field(b, rb)) => {
                            a == b && (*rb || !ra) || *rb && self.same_result(*a, *b)
                        }
                        // A getter fills a field's slot, as TypeScript allows; writing the
                        // field takes a setter `set k` (`upcast_setter`), which must take the
                        // field's type.
                        (Member::Method(ps, a, true, 0), Member::Field(b, rb)) => {
                            ps.is_empty()
                                && match *rb {
                                    true => self.same_result(*a, *b),
                                    false => a == b && setter_param(&ours, n, *b).is_none(),
                                }
                        }
                        // A field holding a function fills a method's slot (`fn_field_method`).
                        (Member::Field(f, _), Member::Method(ps, r, false, 0)) => {
                            self.fn_fills(*f, ps, *r)
                        }
                        (Member::Method(ps, r, g, k), Member::Method(qs, s, h, l)) if x != m => {
                            g == h && k == l && self.same_params(ps, qs) && self.same_result(*r, *s)
                        }
                        (a, b) => a == b,
                    }
            })
        });
        if fits {
            // A conversion of a value: writes through `want` are checked (`upcast_writes`).
            self.synth_ifaces
                .bound_upcasts
                .retain(|p| *p != (have, want));
        }
        if fits && !known {
            self.synth_ifaces.upcasts.push((have, want));
            // The dispatch groups link the two interfaces' slots (`throws/groups.rs`): built
            // again on next use.
            self.groups = None;
        }
        fits
    }

    /// The interfaces whose values the program converts to `iface`, directly or through others.
    pub(crate) fn converting_to(&self, iface: DefId) -> Vec<DefId> {
        let mut out = vec![iface];
        let mut i = 0;
        while let Some(&to) = out.get(i) {
            i += 1;
            for (have, want) in &self.synth_ifaces.upcasts {
                if *want == to && !out.contains(have) {
                    out.push(*have);
                }
            }
        }
        out.remove(0);
        out
    }

    /// An implementation of synthesized interface `iface` for `ty`, a class or struct (generic
    /// or not) that implements each of its interface parts, itself or through a base class, and
    /// has its object part's fields (or, for a `Pick`, implements the picked interface): its
    /// slots are those implementations' methods and the fields' getters (and setters), so the
    /// value is the same object. Made once per definition, over its type parameters.
    pub(crate) fn synth_impl(&mut self, ty: TyId, iface: DefId) -> Option<(u32, Vec<TyId>, TyId)> {
        let (form, _) = self.synth_ifaces.forms.get(&iface)?.clone();
        if let Form::Partial { iface: of, .. } = &form {
            let TyKind::Dyn(of, _) = *self.ty.kind(*of) else {
                return None;
            };
            let (from, _, _) = self.find_impl(ty, of)?;
            let index = self.partial_impl(from, iface)?;
            return self.try_impl(index, ty);
        }
        let TyKind::Adt(d, targs) = self.ty.kind(ty).clone() else {
            return None;
        };
        // Only a nominal type: an object literal implements the interface itself. An object
        // type implements a bound's interface of fields with its own fields.
        let a = self.adt(d)?;
        let anon_ok = a.kind == crate::hir::AdtKind::Anon && self.is_object_bound(iface);
        if self.class_of(ty).is_none() && a.kind != crate::hir::AdtKind::Struct && !anon_ok {
            return None;
        }
        let n = a.generics.len();
        if targs.len() != n {
            return None;
        }
        // Over the definition's type parameters (`Box<T>` implementing `Get<T>` and `Put<T>`),
        // else for this instance only (`Get<number> & Put<number>`).
        let own_ty = crate::collect::shapes::self_type(self, d, n);
        let all = !self.by_instance(ty, own_ty, iface);
        let mut tries = Vec::from_iter(all.then_some((own_ty, n)));
        if own_ty != ty {
            tries.push((ty, 0));
        }
        for (t, k) in tries {
            if !self.synth_ifaces.tried.insert((t, iface)) {
                continue;
            }
            // The implementation outlives a rolled-back check that made it (a trial of a call's
            // type, `JSON.stringify`'s of its argument): so do the getters and setters it calls
            // (`impl_fns`, #4763), or they would be emptied as the trial's orphans.
            let mark = self.impl_fns_mark();
            if let Some(index) = self.synth_impl_of(t, d, k, form.clone(), iface) {
                self.keep_impl_fns_since(mark);
                return self.try_impl(index, ty);
            }
        }
        None
    }

    /// [`Self::synth_impl`] for `own_ty`, definition `d` over its `n` type parameters: the
    /// index of the implementation made.
    fn synth_impl_of(
        &mut self,
        own_ty: TyId,
        d: DefId,
        n: usize,
        form: Form,
        iface: DefId,
    ) -> Option<u32> {
        let parts: Vec<TyId> = match &form {
            Form::Meet { ifaces, .. } => ifaces.clone(),
            Form::Pick { iface, .. } | Form::Partial { iface, .. } => vec![*iface],
        };
        let k = self.iface(iface)?.generics.len();
        let mut slots: Vec<Option<TyId>> = vec![None; k];
        // Per part: the implementation for `own_ty` (or a base class of it).
        let mut impls: Vec<(DefId, u32)> = vec![];
        for &p in &parts {
            let TyKind::Dyn(pd, pargs) = self.ty.kind(p).clone() else {
                return None;
            };
            let (index, iargs, imp_ty) = self.find_impl(own_ty, pd)?;
            if imp_ty != own_ty && !self.is_base_class(imp_ty, own_ty) {
                return None;
            }
            for (&pa, &ia) in pargs.iter().zip(&iargs) {
                if !self.match_ty(pa, ia, &mut slots) {
                    return None;
                }
            }
            impls.push((pd, index));
        }
        let bound = self.is_object_bound(iface);
        if bound {
            // A bound's interface over other type parameters (`T extends { value: U }`): the
            // type's fields give them (`U` is the type of its `value`).
            let own_args = match self.ty.kind(own_ty) {
                TyKind::Adt(_, a) => a.clone(),
                _ => vec![],
            };
            let own = self.adt(d)?.fields.clone();
            let want: Vec<(String, TyId)> = self
                .iface(iface)?
                .fields
                .iter()
                .map(|f| (f.name.clone(), f.ty))
                .collect();
            for (name, fty) in want {
                if let Some(f) = own
                    .iter()
                    .find(|f| f.name == name && f.private_to.is_none())
                {
                    let have = self.subst(f.ty, &own_args);
                    self.match_ty(fty, have, &mut slots);
                }
            }
        }
        let args: Vec<TyId> = slots
            .into_iter()
            .map(|s| s.unwrap_or(self.ty.never))
            .collect();
        let (names, fields): (Vec<String>, Vec<(String, TyId)>) = {
            let i = self.iface(iface)?;
            (
                i.methods.iter().map(|m| m.name.clone()).collect(),
                i.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
            )
        };
        let mut methods = vec![];
        for name in &names {
            methods.push(self.part_slot(&impls, name, false)?);
        }
        let own = self.adt(d)?.fields.clone();
        // `own_ty`'s arguments: a field `val: T` of `Cell<string>` stores a `string`.
        let own_args = match self.ty.kind(own_ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => vec![],
        };
        // How each field is stored: a part's implementation's, or `d`'s own field.
        let mut stored: Vec<Option<SetterSrc>> = vec![];
        for (name, fty) in fields {
            if let Some(m) = self.part_slot(&impls, &name, true) {
                methods.push(m);
                stored.push(self.part_setter(&impls, &name));
                continue;
            }
            let want = self.subst(fty, &args);
            let field = own
                .iter()
                .position(|f| f.name == name && f.private_to.is_none());
            // A required field satisfies a bound's optional one (`T extends { id?: number }`):
            // read, it is present; there is no setter (it can't be made absent).
            let wrapped = field.filter(|&k| {
                let have = self.subst(own[k].ty, &own_args);
                bound
                    && self
                        .ty
                        .opt_payload(want)
                        .is_some_and(|p| self.same_ty(p, have))
            });
            if let Some(k) = wrapped {
                let fty = self.subst(own[k].ty, &own_args);
                methods.push(crate::collect::getters::field_getter_some(
                    self, d, own_ty, k, fty, want,
                ));
                stored.push(None);
                continue;
            }
            // The same type but for what its functions throw, inferred (`() => number` filled
            // by a literal's method), as an object type implements an interface (`object_ifaces`).
            let same = field.filter(|&k| {
                let have = self.subst(own[k].ty, &own_args);
                self.same_ty(have, want)
            });
            let Some(k) = same else {
                // A `get` (and `set`) accessor of the class provides the field.
                let slots = crate::collect::impls::accessor_slots(self, d, own_ty, &name, want);
                // A bound's optional field the type lacks (`T extends { n?: number }` for
                // `{ name: string }`): it reads `undefined`, and a write stops with Node's
                // `TypeError`, as for an object type converted to an interface.
                let absent = field.is_none() && bound && self.ty.opt_payload(want).is_some();
                let (g, set) = match slots {
                    Some(s) => s,
                    None if absent => {
                        methods.push(self.nullable_getter(d, own_ty, &name, want));
                        let def = crate::collect::getters::fixed_shape_setter(
                            self, d, own_ty, &name, want,
                        );
                        stored.push(Some(SetterSrc::Method { def, d, name }));
                        continue;
                    }
                    None => return None,
                };
                methods.push(g);
                // Without a `set`, writing the field throws, as in Node (a part write through
                // a class's accessor is an error, `iface_writes`).
                let set = match set {
                    Some(def) => SetterSrc::Method {
                        def,
                        d,
                        name: name.clone(),
                    },
                    None => SetterSrc::GetterOnly {
                        d,
                        self_ty: own_ty,
                        name: name.clone(),
                        ty: want,
                    },
                };
                stored.push(Some(set));
                continue;
            };
            methods.push(crate::collect::getters::field_getter(
                self, d, own_ty, k, want,
            ));
            stored.push(Some(SetterSrc::Field {
                d,
                self_ty: own_ty,
                index: k,
                ty: want,
            }));
        }
        let setters: Option<Vec<SetterSrc>> = stored.into_iter().collect();
        self.impls.push(ImplDef {
            ty: own_ty,
            generics: n as u32,
            iface,
            iface_args: args,
            methods,
        });
        let index = (self.impls.len() - 1) as u32;
        // A part written through in a way with no setters leaves this one without them too.
        match setters {
            Some(setters) => self.note_setters(index, setters),
            None => self.no_setters_after_write(index),
        }
        Some(index)
    }

    /// Is `base` a base class of class type `t`?
    pub(crate) fn is_base_class(&mut self, base: TyId, t: TyId) -> bool {
        let mut cur = self.base_of(t);
        for _ in 0..64 {
            match cur {
                Some(b) if b == base => return true,
                Some(b) => cur = self.base_of(b),
                None => return false,
            }
        }
        false
    }

    /// How the implementation of the first of `impls` whose interface has field
    /// `name` stores it (`crate::iface_writes`).
    pub(super) fn part_setter(&self, impls: &[(DefId, u32)], name: &str) -> Option<SetterSrc> {
        for &(p, index) in impls {
            let i = self.iface(p)?;
            let Some(f) = i.fields.iter().position(|f| f.name == name) else {
                continue;
            };
            return self.setter_sources(index)?.get(f).cloned();
        }
        None
    }

    /// The method in the slot of member `name` (a field's getter when `field`) of the first of
    /// `impls` (per interface, its implementation) whose interface has it.
    pub(super) fn part_slot(
        &self,
        impls: &[(DefId, u32)],
        name: &str,
        field: bool,
    ) -> Option<DefId> {
        for &(p, index) in impls {
            let i = self.iface(p)?;
            let slot = match field {
                false => i.methods.iter().position(|m| m.name == name),
                true => i
                    .fields
                    .iter()
                    .position(|f| f.name == name)
                    .map(|k| i.methods.len() + k),
            };
            if let Some(s) = slot {
                return self.impls[index as usize].methods.get(s).copied();
            }
        }
        None
    }

    /// For an interface value of `found` where one of `expected` is expected: a setter that
    /// would write a field of `expected` but takes another type, or a field holding a function
    /// that may throw where `expected` has a method.
    pub(crate) fn upcast_member_note(&mut self, expected: TyId, found: TyId) -> Option<String> {
        let (TyKind::Dyn(want, to), TyKind::Dyn(have, from)) =
            (self.ty.kind(expected).clone(), self.ty.kind(found).clone())
        else {
            return None;
        };
        let ours = self.iface_members(have, &from);
        let theirs = self.iface_members(want, &to);
        let throwing = theirs.iter().find_map(|(n, m)| match m {
            Member::Method(..) => ours.iter().find_map(|(o, x)| match x {
                Member::Field(f, _) if o == n => match self.ty.kind(*f) {
                    TyKind::FnPtr { throws, .. } if !self.no_errors(*throws) => Some(n.clone()),
                    _ => None,
                },
                _ => None,
            }),
            _ => None,
        });
        if let Some(name) = throwing {
            let e = self.display(expected);
            return Some(format!("`{name}` holds a function that may throw, which does not fill the method slot of `{e}` yet; an object literal written where `{e}` is expected (`const v: {e} = {{ … }}`) may have such a method"));
        }
        let (name, field, param) = theirs.iter().find_map(|(n, m)| match m {
            Member::Field(b, false) => setter_param(&ours, n, *b).map(|p| (n.clone(), *b, p)),
            _ => None,
        })?;
        let (e, f, p) = (
            self.display(expected),
            self.display(field),
            self.display(param),
        );
        Some(format!("the setter `set {name}` takes a `{p}`, but `{name}` is a `{f}` field of `{e}`, which writes it through that setter; give the setter a `{f}` parameter, or make the field `readonly`"))
    }

    /// After every body is checked, before errors are reported: a value converted to an
    /// interface written through is written through its own (`Ctx::writes_through_upcasts`).
    pub(crate) fn upcast_writes(&mut self) {
        let bound = self.synth_ifaces.bound_upcasts.clone();
        let pairs: Vec<(DefId, DefId)> = (self.synth_ifaces.upcasts.iter())
            .filter(|p| !bound.contains(p))
            .copied()
            .collect();
        self.writes_through_upcasts(&pairs);
    }

    /// After every body is checked: per interface `A` converted to others, the targets in
    /// table order, and per implementation of `A` the implementation of each target for the
    /// same type, made from `A`'s (each target slot is the slot of the same member in `A`).
    pub(crate) fn upcast_tables(
        &mut self,
    ) -> (FxHashMap<DefId, Vec<DefId>>, FxHashMap<u32, Vec<u32>>) {
        let mut targets: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for &(a, b) in &self.synth_ifaces.upcasts {
            targets.entry(a).or_default().push(b);
        }
        let mut impls_of: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        // Implementations made here are visited too: a target converting further gets its own.
        let mut i = 0;
        while i < self.impls.len() {
            let a = self.impls[i].iface;
            if let Some(bs) = targets.get(&a).cloned() {
                let mut v = vec![];
                for b in bs {
                    v.push(self.upcast_impl(i as u32, b));
                }
                impls_of.insert(i as u32, v);
            }
            i += 1;
        }
        (targets, impls_of)
    }

    /// The implementation of interface `b` for the type of implementation `index` (of an
    /// interface whose values convert to `b`): an existing one, or one made of its slots.
    fn upcast_impl(&mut self, index: u32, b: DefId) -> u32 {
        let imp = self.impls[index as usize].clone();
        let a = imp.iface;
        // `b`'s arguments: from the interface types the conversion was checked with, the
        // members agree, so `a`'s implementation arguments give `b`'s by matching its fields
        // and methods; interfaces made here and parents name them directly.
        let known = self.upcast_args(a, &imp.iface_args, b);
        // One object may be both a `Base<number>` and a `Base<string>`, held as an `any` that is
        // cast to each.
        if let Some(j) = self.impls.iter().position(|x| {
            x.iface == b
                && x.ty == imp.ty
                && x.generics == imp.generics
                && (x.iface_args.iter().zip(&known)).all(|(x, k)| k.is_none_or(|k| k == *x))
        }) {
            return j as u32;
        }
        if self.partial_of(b).is_some() {
            if let Some(j) = self.partial_impl(index, b) {
                return j;
            }
        }
        let iface_args: Vec<TyId> = (known.into_iter())
            .map(|k| k.unwrap_or(self.ty.never))
            .collect();
        let (ai, bi) = (
            self.iface(a).expect("ICE: iface"),
            self.iface(b).expect("ICE: iface"),
        );
        let slot_of = |name: &str, field: bool| -> usize {
            let s = match field {
                false => ai.methods.iter().position(|m| m.name == name),
                // A field's slot is filled by our field's getter, or by a getter of that name.
                true => ai
                    .fields
                    .iter()
                    .position(|f| f.name == name)
                    .map(|k| ai.methods.len() + k)
                    .or_else(|| {
                        ai.methods
                            .iter()
                            .position(|m| m.is_getter && m.name == name)
                    }),
            };
            s.expect("ICE: an upcast target member the source lacks")
        };
        // A method of `b` is filled by our method, or by our field holding a function.
        let mut slots: Vec<Result<usize, (usize, usize)>> = (bi.methods.iter().enumerate())
            .map(
                |(j, m)| match ai.methods.iter().position(|x| x.name == m.name) {
                    Some(s) => Ok(s),
                    None => Err((j, slot_of(&m.name, true))),
                },
            )
            .collect();
        slots.extend(bi.fields.iter().map(|f| Ok(slot_of(&f.name, true))));
        let at = |s: usize| *imp.methods.get(s).expect("ICE: upcast slot out of range");
        let mut methods: Vec<DefId> = vec![];
        for s in slots {
            methods.push(match s {
                Ok(s) => at(s),
                Err((j, g)) => self.fn_field_method(&imp, b, j, at(g)),
            });
        }
        if self.iface_written(b) {
            for k in self.setter_fields(b) {
                methods.push(self.upcast_setter(&imp, b, k, &iface_args));
            }
        }
        let (msetters, msrcs) = self.upcast_method_setters(index, b, &iface_args);
        methods.extend(msetters);
        let new = self.impls.len() as u32;
        self.note_method_sources(new, msrcs);
        self.note_placeholders(new, b);
        self.impls.push(ImplDef {
            ty: imp.ty,
            generics: imp.generics,
            iface: b,
            iface_args,
            methods,
        });
        (self.impls.len() - 1) as u32
    }

    /// Does a field of function type `f` fill the slot of a method taking `ps` and returning
    /// `r`: the same parameters and result, no rest parameter, and nothing thrown (a value
    /// read from the field is called, `fn_field_method`)?
    fn fn_fills(&self, f: TyId, ps: &[TyId], r: TyId) -> bool {
        match self.ty.kind(f) {
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => !rest && self.no_errors(*throws) && params == ps && *ret == r,
            _ => false,
        }
    }

    /// The method in the slot of method `j` of interface `b` for the type of implementation
    /// `imp`, where our field's getter `getter` gives a function: one calling that function.
    fn fn_field_method(&mut self, imp: &ImplDef, b: DefId, j: usize, getter: DefId) -> DefId {
        let fn_ty = self.fn_info(getter).ret;
        let TyKind::FnPtr {
            params: tys, ret, ..
        } = self.ty.kind(fn_ty).clone()
        else {
            panic!("ICE: a field filling a method slot holds no function");
        };
        let m = self.iface(b).expect("ICE: iface").methods[j].clone();
        let params: Vec<ParamSig> = tys
            .iter()
            .zip(&m.params)
            .map(|(&ty, p)| ParamSig {
                ty,
                mode: if self.is_copy(ty) {
                    PassMode::Copy
                } else {
                    PassMode::Borrow
                },
                default: None,
                ..p.clone()
            })
            .collect();
        let TyKind::Adt(d, _) = *self.ty.kind(imp.ty) else {
            panic!("ICE: an upcast method for a value that is not an object");
        };
        let host = Host::adt(self, d);
        let targs = (0..imp.generics).map(|i| self.ty.param(i)).collect();
        let name = format!(
            "{}.<fn {}>",
            self.adt(d).map_or("", |a| &a.qual_name),
            m.name
        );
        let target = Target::Getter {
            def: getter,
            targs,
            fn_ty,
        };
        synth_method(self, &host, imp.ty, name, params, ret, false, target)
    }

    /// The setter slot of field `k` of interface `b<args>` (written through) for the type of
    /// implementation `imp` of an interface converting to it: our field's setter slot, else
    /// the setter `set k` our getter `k` has. A getter without one gives a slot that is never
    /// called: a `readonly` field, or one whose write was reported (`Ctx::writes_through_upcasts`).
    fn upcast_setter(&mut self, imp: &ImplDef, b: DefId, k: usize, args: &[TyId]) -> DefId {
        let ai = self.iface(imp.iface).expect("ICE: iface");
        let f = self.iface(b).expect("ICE: iface").fields[k].clone();
        let n = ai.methods.len() + ai.fields.len();
        let slot = match ai.fields.iter().position(|g| g.name == f.name) {
            Some(g) => Some(n + g),
            None => {
                let set = format!("set {}", f.name);
                ai.methods.iter().position(|m| m.name == set)
            }
        };
        if let Some(def) = slot.and_then(|s| imp.methods.get(s)) {
            return *def;
        }
        let TyKind::Adt(d, _) = *self.ty.kind(imp.ty) else {
            panic!("ICE: an upcast setter for a value that is not an object");
        };
        let mut targs = args.to_vec();
        targs.push(imp.ty);
        let ty = self.subst(f.ty, &targs);
        crate::collect::getters::unused_setter(self, d, imp.ty, &f.name, ty)
    }

    /// The arguments of `b` for a value of `a<args>`: through `a`'s parents, else by matching
    /// the members' types (`None`: no member tells).
    fn upcast_args(&mut self, a: DefId, args: &[TyId], b: DefId) -> Vec<Option<TyId>> {
        let parents = self.iface(a).map(|i| i.parents.clone()).unwrap_or_default();
        if let Some(p) = parents.iter().find(|p| p.iface == b) {
            return p.args.iter().map(|&t| Some(self.subst(t, args))).collect();
        }
        let n = self.iface(b).map_or(0, |i| i.generics.len());
        let generic: Vec<TyId> = (0..n as u32).map(|i| self.ty.param(i)).collect();
        let ours = self.iface_members(a, args);
        let theirs = self.iface_members(b, &generic);
        let mut slots: Vec<Option<TyId>> = vec![None; n];
        for (name, m) in &theirs {
            let Some((_, x)) = ours.iter().find(|(o, _)| o == name) else {
                continue;
            };
            match (m, x) {
                (Member::Field(p, _), Member::Field(t, _) | Member::Method(_, t, true, 0)) => {
                    self.match_ty(*p, *t, &mut slots);
                }
                (Member::Method(ps, r, ..), Member::Field(f, _)) => {
                    if let TyKind::FnPtr { params, ret, .. } = self.ty.kind(*f).clone() {
                        for (p, t) in ps.iter().zip(&params) {
                            self.match_ty(*p, *t, &mut slots);
                        }
                        self.match_ty(*r, ret, &mut slots);
                    }
                }
                (Member::Method(ps, r, ..), Member::Method(ts, s, ..)) => {
                    for (p, t) in ps.iter().zip(ts) {
                        self.match_ty(*p, *t, &mut slots);
                    }
                    self.match_ty(*r, *s, &mut slots);
                }
                _ => {}
            }
        }
        slots
    }
}

/// The parameter type of setter `set name` of `ours` when it is not `ty` (`None`: it takes
/// `ty`, or there is no such setter: a write is then reported where it is written).
fn setter_param(ours: &[(String, Member)], name: &str, ty: TyId) -> Option<TyId> {
    let set = format!("set {name}");
    ours.iter().find_map(|(o, m)| match m {
        Member::Method(ps, ..) if *o == set => match ps.as_slice() {
            [p] if *p == ty => None,
            [p, ..] => Some(*p),
            [] => None,
        },
        _ => None,
    })
}

impl Ctx<'_> {
    /// For two of std's `lib.dom` interfaces, which `tsc` relates by their members (most add
    /// members of their own that std doesn't list): does `have` extend `want`, or the base whose
    /// shape `want` has (`HTMLSpanElement` adds no property to `HTMLElement`, `Comment` none to
    /// `CharacterData`, so `Text` converts to it)? `HTMLElement` doesn't convert to
    /// `HTMLAnchorElement` though std lists no member of the latter's own. Any other `want`:
    /// `true` (members decide).
    fn dom_related(&self, have: DefId, want: DefId) -> bool {
        // A program's own interface that extends a DOM one too (`MyEl extends HTMLElement`):
        // it isn't a sibling of it (`HTMLAnchorElement`), as `tsc` sees by the members.
        if !self.std_dom_iface(want) {
            return true;
        }
        let mut shape = want;
        for _ in 0..64 {
            if shape == have || self.iface_extends_def(have, shape, 0) {
                return true;
            }
            let Some(i) = self.iface(shape) else {
                return false;
            };
            let shapes = &crate::lib_dom_names::SAME_SHAPE;
            let Ok(k) = shapes.binary_search_by(|(n, _)| (*n).cmp(i.name.as_str())) else {
                return false;
            };
            let base = shapes[k].1;
            let parent = i
                .parents
                .iter()
                .find(|p| self.iface(p.iface).is_some_and(|pi| pi.name == base));
            match parent {
                Some(p) => shape = p.iface,
                None => return false,
            }
        }
        false
    }

    /// Is `d` an interface of std's `lib.dom` subset (a module of std/lang/dom)?
    pub(crate) fn std_dom_iface(&self, d: DefId) -> bool {
        self.iface(d).is_some_and(|i| {
            let m = &self.modules[i.module];
            m.is_std && m.path.starts_with("std/lang/dom/")
        })
    }

    /// Is `d` a class of std's `lib.dom` subset (`KeyboardEvent`, std/lang/dom/events.velt)?
    pub(crate) fn std_dom_class(&self, d: DefId) -> bool {
        self.adt(d).is_some_and(|a| {
            let m = &self.modules[a.module];
            m.is_std && m.path.starts_with("std/lang/dom/")
        })
    }

    /// Does interface `d` extend `base`, directly or through others?
    pub(crate) fn iface_extends_def(&self, d: DefId, base: DefId, depth: u32) -> bool {
        let Some(i) = self.iface(d) else {
            return false;
        };
        depth < 64
            && i.parents
                .iter()
                .any(|p| p.iface == base || self.iface_extends_def(p.iface, base, depth + 1))
    }
}
