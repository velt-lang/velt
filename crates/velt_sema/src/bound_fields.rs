//! Types whose fields are narrower than an object-type bound's (`T extends { type: string }` with
//! `{ type: "add"; n: number }`), and unions whose members all have the bound's fields, as
//! TypeScript takes them. Generic code reads the bound's fields through the interface made of it
//! ([`Ctx::object_bound`], a field-only interface's own): such a type implements it with getters
//! that read its own field, in a union the one of the member the value is, and convert it as a
//! plain assignment does (`crate::part_access`). Only a field whose value stays what it is
//! converts: a literal to its base type, a member to a union, a class to its base class, a value
//! to `unknown`; not one object made of another, which every read would make again.
//!
//! A write through a field that converts has no setter: the program that has one is an error
//! (`Ctx::no_setters_after_write`), as the object's own field can't hold every such value.
//!
//! A type parameter bounded by a union of object types (`A extends Add | Undo`) reads a member
//! that each of them has through such an interface too ([`FnCx::union_bound_field`]).

use velt_common::Span;

use crate::any::Dynamic;
use crate::body::expr::iface_write::IfaceField;
use crate::body::{FnCx, LocalKind};
use crate::collect::getters::absent_getter;
use crate::ctx::Ctx;
use crate::defs::{Bound, FieldInfo};
use crate::hir::{self, DefId, ExprKind as H, ImplDef, PatKind as P, TyId, TyKind, UseMode};
use crate::iface_writes::SetterSrc;
use crate::impl_fns::ImplFnsMark;

impl Ctx<'_> {
    /// Does `ty` satisfy object-type bound `b` with fields that convert (module docs)? Its
    /// implementation of the bound's interface is made here, once.
    pub(crate) fn converting_bound(&mut self, ty: TyId, b: &Bound) -> bool {
        if !self.field_only.contains_key(&b.iface) && !self.is_object_bound(b.iface) {
            return false;
        }
        let open = |cx: &Self, t: TyId| cx.mentions_params(t) || cx.ty.has_error(t);
        if !matches!(self.ty.kind(ty), TyKind::Adt(..))
            || open(self, ty)
            || b.args.iter().any(|&a| open(self, a))
        {
            return false;
        }
        let fields = self.iface(b.iface).map_or(vec![], |i| i.fields.clone());
        if self.impl_at(ty, b).is_some() {
            return true;
        }
        if let Some(members) = self.union_members(ty) {
            return self.union_impl(ty, &members, b, &fields);
        }
        for f in &fields {
            let want = self.subst(f.ty, &b.args);
            let have =
                (self.public_member_ty(ty, &f.name)).or_else(|| self.own_getter_ty(ty, &f.name));
            let reads = match have {
                Some(have) => self.reads_as(have, want),
                None => self.lacks_optional(ty, f, want).is_some(),
            };
            if !reads {
                return false;
            }
        }
        self.make_converting_impl(ty, b, &fields)
    }

    /// The type the public getter `name` of class instance `ty` gives.
    pub(crate) fn own_getter_ty(&mut self, ty: TyId, name: &str) -> Option<TyId> {
        let TyKind::Adt(d, args) = self.ty.kind(ty).clone() else {
            return None;
        };
        self.class_of(ty)?;
        let found = crate::collect::lookup_method(self, d, &args, name)?;
        let get = self.fn_info(found.def());
        let public = !get.is_private && self.protected_fn(found.def()).is_none();
        let ret = Some(get.ret).filter(|r| get.is_getter && public && *r != self.ty.error)?;
        Some(self.subst(ret, &found.owner_args()))
    }

    /// Is the implementation of `iface`, made of a bound's fields, one for instance `ty` of a generic
    /// class alone, not for all (`own_ty`): does a getter give a nullable field a value of a type of
    /// the class's parameters, which only the instance tells how to convert? Not for an instance
    /// whose own type is known per instantiation.
    pub(crate) fn by_instance(&mut self, ty: TyId, own_ty: TyId, iface: DefId) -> bool {
        if own_ty == ty || !self.is_object_bound(iface) || self.ty.mentions_param(ty) {
            return false;
        }
        let fields = self.iface(iface).map_or(vec![], |i| i.fields.clone());
        fields.iter().any(|f| {
            self.ty.opt_payload(f.ty).is_some()
                && (self.own_getter_ty(own_ty, &f.name)).is_some_and(|t| self.ty.mentions_param(t))
        })
    }

    /// The method giving the bound's field `name` of type `want`, which holds `null` or `undefined`, of
    /// class or object type `ty` without such a field: what its getter of another type gives,
    /// converted at each read, else `undefined`. One whose type doesn't convert (a class instance for
    /// an object type) is no reason to refuse a function that may not read the field: a read is a
    /// `TypeError`.
    pub(crate) fn nullable_getter(&mut self, d: DefId, ty: TyId, name: &str, want: TyId) -> DefId {
        let mark = self.impl_fns_mark();
        let made = match self.own_getter_ty(ty, name) {
            Some(_) => self.made_getter(ty, name, want, |g, obj, span| {
                let of = g.cx.display(obj.ty);
                let prop = velt_syntax::ast::Ident {
                    name: name.to_string(),
                    span,
                };
                let read = g.getter_read(obj, &prop, span).ok()?;
                let read = match g.try_coerce(read, want) {
                    Ok(read) => return Some(read),
                    Err(read) => read,
                };
                // A type each instantiation has: converted as its value is.
                let gives = g.cx.display(read.ty);
                if let Ok(boxed) = g.generic_as_any(read) {
                    return Some(g.cast_dynamic(boxed, want));
                }
                let to = g.cx.display(want);
                let msg = format!("TypeError: the getter `{name}` of `{of}` gives a `{gives}`, which is no `{to}`, the type this field is read as");
                let msg = g.mk(H::Lit(hir::Lit::Str(msg)), g.cx.ty.str_, span);
                let stop = hir::Callee::Intrinsic(hir::Intrinsic::Panic);
                let args = vec![msg];
                let stop = g.mk(H::Call { callee: stop, args }, g.cx.ty.never, span);
                g.try_coerce(stop, want).ok()
            }),
            None => None,
        };
        let Some(made) = made else {
            return absent_getter(self, d, ty, name, want);
        };
        // A generic class's is one for each instance, as its own methods are.
        let class = self.adt(d).filter(|_| self.ty.mentions_param(ty));
        let generics = class.map(|a| a.generics.clone()).unwrap_or_default();
        if let Some(hir::Def::Fn(f)) = &mut self.defs[made.0 as usize] {
            f.generics = generics.names.len() as u32;
        }
        if let crate::defs::DefInfo::Fn(f) = &mut self.info[made.0 as usize] {
            f.generics = generics;
        }
        self.keep_impl_fns_since(mark);
        made
    }

    /// The method giving what getter `name` of class instance `ty` gives, as a `want`.
    fn narrower_getter(&mut self, ty: TyId, name: &str, want: TyId) -> Option<DefId> {
        self.made_getter(ty, name, want, |g, obj, span| {
            let name = name.to_string();
            let prop = velt_syntax::ast::Ident { name, span };
            let read = g.getter_read(obj, &prop, span).ok()?;
            g.try_coerce(read, want).ok()
        })
    }

    /// The implementation of `b`'s interface for `ty` itself at `b`'s arguments, not a generic one.
    fn impl_at(&mut self, ty: TyId, b: &Bound) -> Option<u32> {
        self.impl_index.extend(&self.impls);
        let (exact, _) = self.impl_index.candidates(b.iface, ty);
        exact.filter(|&i| self.impls[i as usize].iface_args == b.args)
    }

    /// Makes the implementation of `b`'s interface for union `ty` where each of its `members`
    /// satisfies `b`: a getter calls that of the member the value is.
    fn union_impl(&mut self, ty: TyId, members: &[TyId], b: &Bound, fields: &[FieldInfo]) -> bool {
        if !members.iter().all(|&m| self.satisfies(m, b, &[])) {
            return false;
        }
        let mark = self.impl_fns_mark();
        let mut methods = vec![];
        for (k, f) in fields.iter().enumerate() {
            let want = self.subst(f.ty, &b.args);
            let mut getters = vec![];
            for &m in members {
                let own = (self.impl_at(m, b)).and_then(|i| {
                    let imp = &self.impls[i as usize];
                    (imp.generics == 0).then(|| imp.methods.get(k).copied())?
                });
                match own.or_else(|| self.part_getter(m, &f.name, want)) {
                    Some(getter) => getters.push(getter),
                    None => return false,
                }
            }
            let made = self.made_getter(ty, &f.name, want, |g, obj, span| {
                g.member_getter_call(obj, members, &getters, want, span)
            });
            match made {
                Some(getter) => methods.push(getter),
                None => return false,
            }
        }
        self.push_bound_impl(ty, b, methods, None, mark);
        true
    }

    fn make_converting_impl(&mut self, ty: TyId, b: &Bound, fields: &[FieldInfo]) -> bool {
        let mark = self.impl_fns_mark();
        let mut methods = vec![];
        for f in fields {
            let want = self.subst(f.ty, &b.args);
            let getter = match self.lacks_optional(ty, f, want) {
                Some(d) if self.dynamic(want).is_some() => {
                    Some(self.absent_dynamic_getter(d, ty, &f.name, want))
                }
                Some(d) => Some(absent_getter(self, d, ty, &f.name, want)),
                None if self.own_getter_ty(ty, &f.name).is_some() => {
                    self.narrower_getter(ty, &f.name, want)
                }
                None => self.part_getter(ty, &f.name, want),
            };
            match getter {
                Some(getter) => methods.push(getter),
                None => return false,
            }
        }
        let setters = self.own_field_setters(ty, b, fields);
        self.push_bound_impl(ty, b, methods, setters, mark);
        true
    }

    /// How `ty` stores the bound's `fields` when each is a field of its own of the same type.
    fn own_field_setters(
        &mut self,
        ty: TyId,
        b: &Bound,
        fields: &[FieldInfo],
    ) -> Option<Vec<SetterSrc>> {
        let TyKind::Adt(d, _) = *self.ty.kind(ty) else {
            return None;
        };
        let mut setters = vec![];
        for f in fields {
            let want = self.subst(f.ty, &b.args);
            let (index, have) = self.field_of(ty, &f.name)?;
            if !self.same_ty(have, want) {
                return None;
            }
            setters.push(SetterSrc::Field {
                d,
                self_ty: ty,
                index: index as usize,
                ty: want,
            });
        }
        Some(setters)
    }

    /// `setters`: how `ty` stores the fields; `None` when it can't be written through.
    fn push_bound_impl(
        &mut self,
        ty: TyId,
        b: &Bound,
        methods: Vec<DefId>,
        setters: Option<Vec<SetterSrc>>,
        mark: ImplFnsMark,
    ) {
        let index = self.impls.len() as u32;
        self.impls.push(ImplDef {
            ty,
            generics: 0,
            iface: b.iface,
            iface_args: b.args.clone(),
            methods,
        });
        match setters {
            Some(setters) => self.note_setters(index, setters),
            None => self.no_setters_after_write(index),
        }
        self.keep_impl_fns_since(mark);
        self.groups_gain(index);
    }

    /// The definition of the class or object type `ty` when it lacks `f`, an optional field of the
    /// bound of type `want`: it reads `undefined`.
    fn lacks_optional(&mut self, ty: TyId, f: &FieldInfo, want: TyId) -> Option<DefId> {
        let TyKind::Adt(d, _) = *self.ty.kind(ty) else {
            return None;
        };
        let undefined = self.ty.nothing_of(want).is_some_and(|n| n.has_undefined())
            || f.optional && self.dynamic(want).is_some();
        let has = |a: &crate::defs::AdtInfo| {
            a.methods.contains_key(&f.name) || a.fields.iter().any(|own| own.name == f.name)
        };
        let lacks = undefined && self.adt(d).is_some_and(|a| !has(a));
        (lacks && self.own_getter_ty(ty, &f.name).is_none()).then_some(d)
    }

    /// The interface and arguments of `t` when it is one made of a bound's fields.
    pub(crate) fn union_bound_args(&self, t: TyId) -> Option<(DefId, Vec<TyId>)> {
        match self.ty.kind(t) {
            TyKind::Dyn(d, args) if self.is_object_bound(*d) => Some((*d, args.clone())),
            _ => None,
        }
    }

    /// The type of the field `name` a value of type `t` has, not a private one: of a union, the
    /// union of its members' (each has it).
    pub(crate) fn public_member_ty(&mut self, t: TyId, name: &str) -> Option<TyId> {
        if let Some(members) = self.union_members(t) {
            let mut tys = vec![];
            for m in members {
                tys.push(self.public_member_ty(m, name)?);
            }
            return Some(self.union_of(&tys, false, Span::DUMMY));
        }
        if let TyKind::Adt(d, _) = *self.ty.kind(t) {
            let private = |f: &FieldInfo| f.name == name && f.private_to.is_some();
            if self.adt(d)?.fields.iter().any(private) || self.protected_field(d, name).is_some() {
                return None;
            }
        }
        self.member_field_ty(t, name)
    }

    /// Is a value of type `have` a `want` as it is (module docs)?
    fn reads_as(&mut self, have: TyId, want: TyId) -> bool {
        if self.same_ty(have, want) {
            return true;
        }
        if matches!(self.dynamic(want), Some(Dynamic::Any | Dynamic::Unknown)) {
            return true;
        }
        if let TyKind::Option(p, n) = *self.ty.kind(have) {
            let TyKind::Option(q, m) = *self.ty.kind(want) else {
                return false;
            };
            return (m.has_null() || !n.has_null())
                && (m.has_undefined() || !n.has_undefined())
                && self.reads_as(p, q);
        }
        if let Some(q) = self.ty.opt_payload(want) {
            return self.reads_as(have, q);
        }
        if let Some(members) = self.union_members(have) {
            return members.into_iter().all(|m| self.reads_as(m, want));
        }
        if let Some(members) = self.union_members(want) {
            return members.into_iter().any(|m| self.reads_as(have, m));
        }
        if self.lit_value(have).is_some() {
            let base = self.widened(have);
            // A number literal's type is an integer underneath, a `number` in JavaScript.
            let number = self.ty.is_numeric(base) && want == self.ty.f64;
            return base != have && (number || self.same_ty(base, want));
        }
        // The conversion makes a wrapper around the function; `===` leads through it where the
        // bound's takes any arguments, and otherwise each read is another function (#4991).
        if matches!(self.ty.kind(want), TyKind::FnPtr { .. })
            && matches!(self.ty.kind(have), TyKind::FnPtr { .. })
        {
            return self.satisfies_constraint(have, want);
        }
        self.class_of(want).is_some() && self.is_base_class(want, have)
    }

    /// The bound a union of object types `u` gives a type parameter: the fields its members all
    /// have. `None` without any.
    fn union_bound_of(
        &mut self,
        u: TyId,
        env: &crate::resolve::TyEnv,
        span: Span,
    ) -> Option<Bound> {
        let first = *self.union_members(u)?.first()?;
        let names: Vec<String> = match self.ty.kind(first) {
            TyKind::Adt(d, _) => (self.adt(*d)?.fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            TyKind::Dyn(d, _) => (self.iface(*d)?.fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            _ => return None,
        };
        let mut fields = vec![];
        for name in names {
            if let Some(t) = self.public_member_ty(u, &name) {
                fields.push((name, t));
            }
        }
        if fields.is_empty() {
            return None;
        }
        let (d, args): (DefId, Vec<TyId>) = self.anon_def(&fields, env.module);
        let object = self.ty.intern(TyKind::Adt(d, args));
        self.object_bound(object, env, span)
    }
}

impl FnCx<'_, '_> {
    /// What the getter of the member that union value `obj` is gives, of `getters` (one per
    /// member of `members`, each a method returning a `want`).
    fn member_getter_call(
        &mut self,
        obj: hir::Expr,
        members: &[TyId],
        getters: &[DefId],
        want: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let (def, _) = self.cx.union_def(obj.ty)?;
        let mut arms = vec![];
        for (v, (&m, &getter)) in members.iter().zip(getters).enumerate() {
            let l = self.new_local("<member>", m, false, span, LocalKind::Bind);
            let pat = |kind, ty| hir::Pat { kind, ty, span };
            let member = pat(P::Binding(l, UseMode::Borrow), m);
            let this = self.mk(H::Local(l, UseMode::Borrow), m, span);
            let call = H::Call {
                callee: hir::Callee::Def(getter, vec![]),
                args: vec![this],
            };
            arms.push(hir::Arm {
                pat: pat(
                    P::Variant {
                        def,
                        variant: v as u32,
                        args: vec![member],
                    },
                    obj.ty,
                ),
                guard: None,
                body: self.mk(call, want, span),
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(obj),
            arms,
        };
        Some(self.mk(kind, want, span))
    }

    /// Member `name` of a value of type parameter `t` whose bound is a union of object types that
    /// all have it (module docs). Each instantiation is asked for it (`note_part_access`).
    pub(crate) fn union_bound_field(&mut self, t: TyId, name: &str) -> Option<IfaceField> {
        let u = self.union_bound(t)?;
        self.cx.public_member_ty(u, name)?;
        let env = self.env.clone();
        let b = self.cx.union_bound_of(u, &env, Span::DUMMY)?;
        let i = self.cx.iface(b.iface)?;
        let index = i.fields.iter().position(|f| f.name == name)?;
        let (ty, readonly) = (i.fields[index].ty, i.fields[index].readonly);
        let ty = self.cx.subst(ty, &b.args);
        Some(IfaceField {
            iface: b.iface,
            args: b.args,
            index,
            ty,
            readonly,
            on_param: true,
            method: false,
            part: true,
        })
    }
}
