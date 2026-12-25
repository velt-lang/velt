//! Reads and writes of a member of an intersection's object part in generic code (`props.extra`
//! for `props: P & { extra?: string }`, `crate::intersection_members`), at every instantiation.
//!
//! The member is read as the part declares it (`string | undefined`), through the interface made
//! of the part. The object type the intersection reduces to may hold it as another type: `P`
//! may have the field too (`{ extra: string }`, `{ extra: "a" | "b" }`), be a class, a union or
//! `any`. Each such access is a requirement (`TyOp::Convert` from the receiver's type to the
//! part's interface, as `crate::generic_spread` has them), reduced at each instantiation
//! ([`Ctx::reduce_part_access`]) once the receiver's type is known: the type implements the
//! interface there, each getter converting the field's value as a plain assignment does, or the
//! access is an error.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::expr::iface_write::IfaceField;
use crate::body::recheck::Mark;
use crate::body::{FnCx, Frame, LocalKind, Want};
use crate::collect::getters::{getter_def, setter_def, some_setter};
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FieldInfo, FnKind, ThisSig};
use crate::hir::{
    Def, DefId, ExprKind as H, ImplDef, LitValue, PassMode, TyId, TyKind, TyOp, UseMode,
};
use crate::iface_writes::SetterSrc;
use crate::resolve::TyEnv;

impl FnCx<'_, '_> {
    /// The access at `span` (an expression of type `ty`) of member `f` of an object part of the
    /// intersection type `recv`: its requirement (module docs).
    pub(crate) fn note_part_access(
        &mut self,
        recv: TyId,
        f: &IfaceField,
        ty: TyId,
        write: bool,
        span: Span,
    ) {
        if !f.part {
            return;
        }
        let part = (self.cx.ty).intern(TyKind::Dyn(f.iface, f.args.clone()));
        // The member's name, twice for a write.
        let name = (self.cx.iface(f.iface)).map(|i| i.fields[f.index].name.clone());
        let name = self.cx.lit_type(LitValue::Str(name.unwrap_or_default()));
        let mut args = vec![recv, part, name];
        if write {
            args.push(name);
        }
        let level = &mut self.cx.type_level;
        let site = level.converts.len() as u32;
        let op = (self.cx.ty).intern(TyKind::Op(TyOp::Convert(site), args));
        level.op_sites.entry(op).or_insert(span);
        level.op_modules.entry(op).or_insert(self.module);
        level.converts.insert((recv, ty, span), op);
    }
}

impl Ctx<'_> {
    /// The requirement of an access of an intersection's part (module docs) with known types:
    /// `recv` implements the part's interface `iface<args>`, and takes a `write` of the member
    /// `name` as the part declares it. `Error` (reported at `span`) otherwise.
    pub(crate) fn reduce_part_access(
        &mut self,
        recv: TyId,
        (iface, args): (DefId, Vec<TyId>),
        (name, write): (TyId, bool),
        span: Span,
    ) -> TyId {
        // A value of type `never` has no members to read: lowering stops there.
        if self.ty.is_bottom(recv) {
            return recv;
        }
        let name = match self.lit_value(name) {
            Some(LitValue::Str(name)) => name.to_string(),
            _ => return self.ty.error,
        };
        if self.class_method_read(recv, &name) {
            let tn = self.display(recv);
            self.error(
                Diagnostic::error(
                    format!("this generic function reads `{name}` as a function-typed member, which is a method of the class at this instantiation (`{tn}`): not supported yet (#350)"),
                    span,
                )
                .with_note(format!("pass an object with a function for `{name}` (`{{ {name}: (…) => c.{name}(…) }}`), or declare it in the class as a field")),
            );
            return self.ty.error;
        }
        let index = match self.part_impl(recv, iface, &args) {
            Ok(index) => index,
            Err(name) => {
                let (tn, pn) = (self.display(recv), self.iface_name(iface));
                self.error(
                    Diagnostic::error(
                        format!("this generic function reads `{name}` as a member of `{pn}`, which `{tn}` does not hold as that type at this instantiation: not supported yet (#350)"),
                        span,
                    )
                    .with_note(format!("the value's own `{name}` can't be converted to the type `{pn}` gives it; give both the same type")),
                );
                return self.ty.error;
            }
        };
        if !write {
            return recv;
        }
        let Some(index) = index else {
            return self.write_through_value(recv, &name, span);
        };
        let k = (self.iface(iface)).and_then(|i| i.fields.iter().position(|f| f.name == name));
        let Some(k) = k else {
            return recv;
        };
        let src = self.setter_sources(index).and_then(|s| s.get(k));
        let method = matches!(src, Some(SetterSrc::Method { .. }));
        let field = matches!(src, Some(SetterSrc::Field { .. }));
        let want = (self.iface(iface)).map_or(self.ty.error, |i| i.fields[k].ty);
        let want = self.subst(want, &args);
        let own = self.field_of(recv, &name).map(|(_, own)| own);
        // A part of the member written goes back through the setter: into a required field too.
        let some = own.is_some_and(|o| {
            self.ty
                .opt_payload(want)
                .is_some_and(|p| self.same_ty(p, o))
        });
        let whole = some || !self.part_written(iface, k);
        if field || (method && whole && !self.part_ifaces.unwritable.contains(&(index, k))) {
            return recv;
        }
        let (tn, pn) = (self.display(recv), self.iface_name(iface));
        // The object's own field of another type, else a member no field of it holds alone (an
        // accessor's, a union's, one of an `any`).
        let other = own.is_some_and(|own| !self.same_ty(own, want));
        let note = match other {
            true => format!("the object's own `{name}` has another type, so TypeScript lets the write store a value it can't hold; give both the same type"),
            false => format!("write `{name}` where the value's own type is known, or pass a function that writes it"),
        };
        self.error(
            Diagnostic::error(
                format!("this generic function writes `{name}` as a member of `{pn}`, which a `{tn}` can't take at this instantiation: not supported yet (#350)"),
                span,
            )
            .with_note(note),
        );
        self.ty.error
    }

    /// Interface value `recv` takes a write of its member `name` through its own table, whose
    /// implementations then have setters. `Error` (reported at `span`) when one can't.
    fn write_through_value(&mut self, recv: TyId, name: &str, span: Span) -> TyId {
        let TyKind::Dyn(own, _) = *self.ty.kind(recv) else {
            return recv;
        };
        let k = (self.iface(own)).and_then(|i| i.fields.iter().position(|f| f.name == name));
        let Some(k) = k else {
            return recv;
        };
        if !self.part_ifaces.through_values.insert((own, k)) {
            return recv;
        }
        self.note_field_written(own, k, span);
        if !self.mark_iface_written(own, span) {
            return self.ty.error;
        }
        // The interfaces whose values convert to it (`M` to `M & { n: number }`) too.
        self.upcast_writes();
        let stuck = (0..self.impls.len() as u32).any(|i| {
            let iface = self.impls[i as usize].iface;
            self.iface_written(iface)
                && !self.part_ifaces.holds(iface)
                && (self.setter_sources(i).into_iter().flatten())
                    .any(|s| matches!(s, SetterSrc::Missing { .. }))
        });
        if !stuck {
            return recv;
        }
        let tn = self.display(recv);
        self.error(
            Diagnostic::error(
                format!("this generic function writes `{name}` of a `{tn}` at this instantiation, and a value of the program gives it with a getter and no setter"),
                span,
            )
            .with_note(format!("Node throws a `TypeError` for such a value; add `set {name}(v)` to it")),
        );
        self.ty.error
    }

    /// The implementation of part interface `iface<args>` for the concrete type `recv`, made
    /// where there is none; `None` when an interface value gives the members through its own
    /// table, `Err` with the member that can't be read as the part declares it.
    fn part_impl(
        &mut self,
        recv: TyId,
        iface: DefId,
        args: &[TyId],
    ) -> Result<Option<u32>, String> {
        // A class instance brand's values are the class's (`crate::intersection_class_parts`).
        let brand = (self.brand_base(recv)).and_then(|b| Some((self.class_of(b)?.0, b)));
        let given = recv;
        let recv = brand.map_or(recv, |(_, base)| base);
        let key = (recv, iface, args.to_vec());
        if let Some(&found) = self.part_ifaces.impls.get(&key) {
            return Ok(found);
        }
        // An object that holds the members as the part declares them, also a generic
        // interface's (`crate::intersection_members`).
        self.link_part_iface(iface, given);
        let found = self.make_part_impl(recv, brand, iface, args)?;
        self.part_ifaces.impls.insert(key, found);
        Ok(found)
    }

    /// [`Self::part_impl`] not known yet. `brand`: the class of `recv` and its type, where it is
    /// the class of a class instance brand.
    fn make_part_impl(
        &mut self,
        recv: TyId,
        brand: Option<(DefId, TyId)>,
        iface: DefId,
        args: &[TyId],
    ) -> Result<Option<u32>, String> {
        self.impl_index.extend(&self.impls);
        let (exact, generic) = self.impl_index.candidates(iface, recv);
        crate::check_work::add_part_impl_steps(1 + generic.len() as u64);
        for i in exact.into_iter().chain(generic) {
            if let Some((_, have, _)) = self.try_impl(i, recv) {
                if have.iter().zip(args).all(|(&h, &a)| self.same_ty(h, a)) {
                    return Ok(Some(i));
                }
            }
        }
        let fields = self.iface(iface).map_or(vec![], |i| i.fields.clone());
        if let Some(class) = brand {
            let found: Vec<(String, TyId)> = (fields.iter())
                .map(|f| (f.name.clone(), self.subst(f.ty, args)))
                .collect();
            let made = self.class_part_impl(class, iface, args.to_vec(), &found);
            let first = || fields.first().map_or(String::new(), |f| f.name.clone());
            return made.map(Some).ok_or_else(first);
        }
        if matches!(self.ty.kind(recv), TyKind::Dyn(..)) && self.dynamic(recv).is_none() {
            // Through its own table where that gives each member as the part does.
            let mut same = true;
            for f in &fields {
                let want = self.subst(f.ty, args);
                same &= match self.own_member_ty(recv, &f.name) {
                    Some(t) => self.same_ty(t, want),
                    None => true,
                };
            }
            if same {
                return Ok(None);
            }
        } else if let Some(i) = self.object_iface_impl(recv, iface, args) {
            return Ok(Some(i));
        }
        self.converting_part_impl(recv, iface, args, &fields)
            .map(Some)
    }

    /// The implementation whose getters read each member of `recv` as `recv.name` does and
    /// convert it as a plain assignment does.
    fn converting_part_impl(
        &mut self,
        recv: TyId,
        iface: DefId,
        args: &[TyId],
        fields: &[FieldInfo],
    ) -> Result<u32, String> {
        let index = self.impls.len() as u32;
        let mark = self.impl_fns_mark();
        let mut methods = vec![];
        let mut sources = vec![];
        for (k, f) in fields.iter().enumerate() {
            let want = self.subst(f.ty, args);
            let getter = self.part_getter(recv, &f.name, want);
            methods.push(getter.ok_or_else(|| f.name.clone())?);
            sources.push(self.part_store(recv, index, k, &f.name, want));
        }
        self.impls.push(ImplDef {
            ty: recv,
            generics: 0,
            iface,
            iface_args: args.to_vec(),
            methods,
        });
        self.note_setters(index, sources);
        self.keep_impl_fns_since(mark);
        self.groups_gain(index);
        Ok(index)
    }

    /// The setter of member `name` (field `k` of the part's interface, of type `want`) of `recv`
    /// in implementation `index`: of the object's own field when it has the part's type, or that
    /// type without `undefined` (writing `undefined` is a `TypeError`). Any other write is an
    /// error (`PartIfaces::unwritable`).
    fn part_store(
        &mut self,
        recv: TyId,
        index: u32,
        k: usize,
        name: &str,
        want: TyId,
    ) -> SetterSrc {
        let own = match self.ty.kind(recv).clone() {
            TyKind::Adt(d, targs) if targs.is_empty() => {
                self.field_of(recv, name).map(|(i, ty)| (d, i as usize, ty))
            }
            _ => None,
        };
        if let Some((d, i, ty)) = own {
            if self.same_ty(ty, want) {
                return SetterSrc::Field {
                    d,
                    self_ty: recv,
                    index: i,
                    ty,
                };
            }
            let payload = self.ty.opt_payload(want);
            if payload.is_some_and(|p| self.same_ty(p, ty)) {
                return SetterSrc::Method {
                    def: some_setter(self, d, recv, i, want),
                    d,
                    name: name.into(),
                };
            }
        }
        self.part_ifaces.unwritable.insert((index, k));
        // Never called: the write is reported.
        let Some(d) = self.prelude_adt("Error") else {
            return SetterSrc::Missing {
                span: Span::DUMMY,
                name: name.into(),
            };
        };
        let def = setter_def(self, d, recv, name, want, false, |_, _| None);
        if self.adt_info_of(recv).is_none() {
            if let Some(Def::Fn(f)) = &mut self.defs[def.0 as usize] {
                f.self_ty = None;
            }
        }
        SetterSrc::Method {
            def,
            d,
            name: name.into(),
        }
    }

    /// The method reading `this.name` of a `recv` as a `want`; `None` when it does not convert.
    pub(crate) fn part_getter(&mut self, recv: TyId, name: &str, want: TyId) -> Option<DefId> {
        self.made_getter(recv, name, want, |g, obj, span| {
            let prop = ast::Ident {
                name: name.to_string(),
                span,
            };
            let read = g.field_access(obj, &prop, Want::Move, span)?;
            let read = match g.try_coerce(read, want) {
                Ok(h) => return Some(h),
                Err(read) => read,
            };
            // A function where one that takes any arguments is expected (`(...args: any[]) =>
            // any`): called through an `any`, which converts them.
            let (TyKind::FnPtr { .. }, TyKind::FnPtr { .. }) =
                (g.cx.ty.kind(read.ty), g.cx.ty.kind(want))
            else {
                return None;
            };
            let any = g.any_ty()?;
            let boxed = g.try_coerce(read, any).ok()?;
            g.try_coerce(boxed, want).ok()
        })
    }

    /// The method giving member `name` of a `recv` as a `want`: what `value` makes of the
    /// receiver; `None` when it makes nothing or reports an error.
    pub(crate) fn made_getter(
        &mut self,
        recv: TyId,
        name: &str,
        want: TyId,
        value: impl FnOnce(&mut FnCx, crate::hir::Expr, Span) -> Option<crate::hir::Expr>,
    ) -> Option<DefId> {
        let (module, span, owner) = match self.adt_info_of(recv) {
            Some((d, m, s)) => (m, s, Some(d)),
            None => (0, Span::DUMMY, None),
        };
        let fname = format!("{}.<{name}>", self.display(recv));
        let mut info =
            crate::collect::fn_placeholder(fname.clone(), span, span, module, FnKind::Method, None);
        info.this = Some(ThisSig {
            ty: recv,
            mode: PassMode::Borrow,
        });
        info.ret = want;
        info.fixed_modes = true;
        info.state = BodyState::Done;
        info.owner = owner;
        let def = self.alloc_def(span, DefInfo::Fn(Box::new(info)));

        let mark = Mark::here(self);
        let env = TyEnv::new(module, &[]);
        let mut g = FnCx::new(self, module, env, Frame::new(FnKind::Method, Some(want)));
        g.body_def = Some(def);
        g.owner = owner;
        g.cx.checking.push(def);
        let this = g.new_local("this", recv, false, span, LocalKind::This);
        let obj = g.mk(H::Local(this, UseMode::Borrow), recv, span);
        let value = value(&mut g, obj, span);
        g.cx.checking.pop();
        let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
        let failed = mark.own_failed(g.cx);
        drop(g);
        let Some(value) = value.filter(|_| !failed) else {
            mark.rollback(self);
            return None;
        };
        let mut body = getter_def(fname, 0, recv, want, value, span);
        // A union's, an interface value's or a dynamic value's is no method of a definition.
        body.self_ty = owner.map(|_| recv);
        body.body.locals = frame.locals;
        if let DefInfo::Fn(i) = &mut self.info[def.0 as usize] {
            i.local_kinds = frame.kinds;
            // The member may be a getter of the object that throws (#5583).
            i.throw_srcs = frame.uncaught;
        }
        self.defs[def.0 as usize] = Some(Def::Fn(body));
        Some(def)
    }

    /// Is member `name` a method of the class instance type (or brand of one) `recv`?
    fn class_method_read(&mut self, recv: TyId, name: &str) -> bool {
        let recv = self.brand_base(recv).unwrap_or(recv);
        let Some((d, args)) = self.class_of(recv) else {
            return false;
        };
        match crate::collect::lookup_method(self, d, &args, name) {
            Some(crate::collect::Found::Class { m, .. }) => {
                !m.is_static && !self.fn_info(m.def).is_getter
            }
            Some(crate::collect::Found::Default { .. }) => true,
            None => false,
        }
    }

    /// The type interface value `recv` gives member `name`: a field's or a getter's.
    fn own_member_ty(&mut self, recv: TyId, name: &str) -> Option<TyId> {
        if let Some(t) = self.member_field_ty(recv, name) {
            return Some(t);
        }
        let (d, args) = self.iface_member(recv)?;
        let get = self.iface(d)?.methods.iter();
        let ret = get.clone().find(|m| m.is_getter && m.name == name)?.ret;
        Some(self.subst(ret, &args))
    }

    fn adt_info_of(&self, t: TyId) -> Option<(DefId, usize, Span)> {
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        self.adt(*d).map(|a| (*d, a.module, a.span))
    }
}
