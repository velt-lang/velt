//! A class instance brand (`crate::brands`: `C & { $set(v: C): void }`, sigx's `Signal<T>` at a
//! class `T`) as the value of an intersection with a type parameter part in generic code
//! (`s.$set(v)` for `s: Signal<T>`, `crate::intersection_members`): generic code reads the
//! object part's members through an interface made of that part, which the brand's class
//! implements here, for that one brand's class type. Each member is read from the object at run
//! time, as through `any`, and checked as the member's type then (a reactive proxy's `get` trap
//! provides `$set`; the class's own fields are read through its `any` table too). A write of
//! such a member through the interface is an error (`crate::part_access`). A getter of the class
//! is called as itself, so that what it throws is known.

use velt_common::Span;

use crate::collect::getters::{getter_def, unused_setter};
use crate::collect::{lookup_method, Found};
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, ThisSig, ThrowSrc};
use crate::hir::{
    self, Callee, Def, DefId, ExprKind as H, ImplDef, Intrinsic, LocalId, PassMode, TyId, UseMode,
};
use crate::iface_writes::SetterSrc;

impl Ctx<'_> {
    /// The impl of part interface `iface` (made of `part`) for the class of brand `r`, when `r`
    /// brands a class instance and its object part has `part`'s fields. True when `r` is such a
    /// brand (linked here or not).
    pub(crate) fn link_class_part_iface(&mut self, iface: DefId, part: TyId, r: TyId) -> bool {
        let (Some(base), Some(tag)) = (self.brand_base(r), self.brand_tag(r)) else {
            return false;
        };
        // A record's view by its named members (`crate::index_signatures`) is no instance.
        if !self.brand_operand(base) || self.brandable(base) {
            return false;
        }
        let Some((class, _)) = self.class_of(base) else {
            return false;
        };
        let hir::TyKind::Adt(brand, _) = *self.ty.kind(r) else {
            return false;
        };
        if self.part_ifaces.linked_brands.contains(&(iface, brand)) {
            return true;
        }
        let have = self.public_fields(tag);
        let want = self.public_fields(part);
        let n = self.iface(iface).map_or(0, |i| i.generics.len());
        let mut slots: Vec<Option<TyId>> = vec![None; n];
        let mut found = vec![];
        for f in &want {
            let Some(g) = have.iter().find(|g| g.name == f.name) else {
                return true;
            };
            let ty = self.read_ty(g);
            let part = self.read_ty(f);
            if !self.match_ty(part, ty, &mut slots) {
                return true;
            }
            found.push((g.name.clone(), ty));
        }
        let Some(args) = slots.into_iter().collect::<Option<Vec<TyId>>>() else {
            return true;
        };
        for (f, &(_, ty)) in want.iter().zip(&found) {
            let part = self.read_ty(f);
            if self.subst(part, &args) != ty {
                return true;
            }
        }
        if self
            .class_part_impl((class, base), iface, args, &found)
            .is_some()
        {
            self.part_ifaces.linked_brands.insert((iface, brand));
        }
        true
    }

    /// The impl of part interface `iface<args>` for class instance type `base` (of `class`),
    /// each of its members (`found`: name and type) read from the object through `any`, or by the
    /// class's own getter.
    pub(crate) fn class_part_impl(
        &mut self,
        (class, base): (DefId, TyId),
        iface: DefId,
        args: Vec<TyId>,
        found: &[(String, TyId)],
    ) -> Option<u32> {
        // Without `any` in the program (no prelude) nothing reads a member the class lacks.
        let defs = self.any?;
        let any_ty = self.ty.intern(hir::TyKind::Dyn(defs.any, vec![]));
        let imp = self.any_impl()?;
        let span = self.adt(class).map_or(Span::DUMMY, |a| a.span);
        let mark = self.impl_fns_mark();
        let methods = (found.iter())
            .map(|(name, ty)| {
                let any = (any_ty, imp);
                (self.own_getter(class, base, name, *ty, any, span))
                    .unwrap_or_else(|| self.dynamic_getter(class, base, name, *ty, any, span))
            })
            .collect();
        // Never called: a write that reaches the class is reported (`crate::part_access`).
        let index = self.impls.len() as u32;
        let mut setters = vec![];
        for (k, (name, ty)) in found.iter().enumerate() {
            self.part_ifaces.unwritable.insert((index, k));
            setters.push(SetterSrc::Method {
                def: unused_setter(self, class, base, name, *ty),
                d: class,
                name: name.clone(),
            });
        }
        self.impls.push(ImplDef {
            ty: base,
            generics: 0,
            iface,
            iface_args: args,
            methods,
        });
        self.note_setters(index, setters);
        self.keep_impl_fns_since(mark);
        Some(index)
    }

    /// The same by the getter `name` the class has, whose errors the read then throws (#5583);
    /// `None` when it has none that gives a `ty`. A typed proxy's is read as by a
    /// [`Self::dynamic_getter`], whose name this one has.
    fn own_getter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        name: &str,
        ty: TyId,
        any: (TyId, u32),
        span: Span,
    ) -> Option<DefId> {
        let (_, args) = self.class_of(self_ty)?;
        let found = lookup_method(self, d, &args, name)?;
        let owner = found.owner_args();
        let get = found.def();
        let info = self.fn_info(get);
        if !matches!(found, Found::Class { .. }) || found.is_static() || !info.is_getter {
            return None;
        }
        let ret = info.ret;
        // An optional member (`{ extra?: string }`) of a getter that always gives one.
        let own = self.subst(ret, &owner);
        let wraps = own != ty;
        if wraps && self.ty.opt_payload(ty) != Some(own) {
            return None;
        }
        // As a slot of an interface takes it.
        self.fn_info_mut(get).fixed_modes = true;
        let callee = match self.vslot(d, name) {
            Some(slot) => Callee::Virtual { slot },
            None => Callee::Def(get, owner.clone()),
        };
        let qual = self.adt(d).map(|a| a.qual_name.clone())?;
        let throws = vec![ThrowSrc::Call(get, owner, span)];
        let (def, this) =
            self.member_getter(d, self_ty, format!("{qual}.<any {name}>"), ty, throws);
        let proxied = (self.program_constructs_proxies()).then(|| {
            // A typed proxy answers through its `get` trap (`body::expr::proxy_getters`).
            let is = hir::Expr {
                kind: H::Call {
                    callee: Callee::Intrinsic(Intrinsic::IsTypedProxy),
                    args: vec![this.clone()],
                },
                ty: self.ty.bool_,
                span,
            };
            (is, self.read_by_name(def, this.clone(), name, ty, any))
        });
        let mut value = hir::Expr {
            kind: H::Call {
                callee,
                args: vec![this],
            },
            ty: own,
            span,
        };
        if wraps {
            value = hir::Expr {
                kind: H::WrapSome(Box::new(value)),
                ty,
                span,
            };
        }
        if let Some((is, read)) = proxied {
            value = hir::Expr {
                kind: H::If {
                    cond: Box::new(is),
                    then: Box::new(read),
                    els: Box::new(value),
                },
                ty,
                span,
            };
        }
        let fname = self.fn_info(def).name.clone();
        self.defs[def.0 as usize] = Some(Def::Fn(getter_def(fname, 0, self_ty, ty, value, span)));
        Some(def)
    }

    /// The declaration of a getter `fname` of class instance type `self_ty` (of class `d`) of
    /// type `ty` that throws `throws`, and its `this`; the body comes after.
    fn member_getter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        fname: String,
        ty: TyId,
        throws: Vec<ThrowSrc>,
    ) -> (DefId, hir::Expr) {
        let (module, span) = self.adt(d).map_or((0, Span::DUMMY), |a| (a.module, a.span));
        let mut info =
            crate::collect::fn_placeholder(fname, span, span, module, FnKind::Method, None);
        info.this = Some(ThisSig {
            ty: self_ty,
            mode: PassMode::Borrow,
        });
        info.ret = ty;
        info.fixed_modes = true;
        info.state = BodyState::Done;
        info.owner = Some(d);
        info.local_kinds = vec![crate::body::LocalKind::This];
        info.throw_srcs = throws;
        let this = hir::Expr {
            kind: H::Local(LocalId(0), UseMode::Borrow),
            ty: self_ty,
            span,
        };
        (self.alloc_def(span, DefInfo::Fn(Box::new(info))), this)
    }

    /// A getter `C.<any name>` (the name velt_vir's typed proxies know it by) of the class
    /// instance type `self_ty` (of class `d`) that reads member
    /// `name` from the object through `any` and converts it to `ty`.
    fn dynamic_getter(
        &mut self,
        d: DefId,
        self_ty: TyId,
        name: &str,
        ty: TyId,
        any: (TyId, u32),
        span: Span,
    ) -> DefId {
        let qual = self
            .adt(d)
            .map_or_else(String::new, |a| a.qual_name.clone());
        let fname = format!("{qual}.<any {name}>");
        let (def, this) = self.member_getter(d, self_ty, fname.clone(), ty, vec![]);
        let value = self.read_by_name(def, this, name, ty, any);
        self.defs[def.0 as usize] = Some(Def::Fn(getter_def(fname, 0, self_ty, ty, value, span)));
        def
    }

    /// Member `name` of the object `this`, read through `any` in function `def` and converted to
    /// `ty`.
    fn read_by_name(
        &mut self,
        def: DefId,
        this: hir::Expr,
        name: &str,
        ty: TyId,
        (any, imp): (TyId, u32),
    ) -> hir::Expr {
        let (self_ty, span) = (this.ty, this.span);
        self.note_dyn_members(Some(def));
        let call = |i: Intrinsic, args: Vec<hir::Expr>, ty: TyId| hir::Expr {
            kind: H::Call {
                callee: Callee::Intrinsic(i),
                args,
            },
            ty,
            span,
        };
        let shared = call(Intrinsic::Share, vec![this], self_ty);
        let boxed = hir::Expr {
            kind: H::ToDyn {
                expr: Box::new(shared),
                impl_index: imp,
            },
            ty: any,
            span,
        };
        let key = hir::Expr {
            kind: H::Lit(hir::Lit::Str(name.to_string())),
            ty: self.ty.str_,
            span,
        };
        let read = call(Intrinsic::AnyGet, vec![boxed, key], any);
        call(Intrinsic::AnyTo, vec![read], ty)
    }
}
