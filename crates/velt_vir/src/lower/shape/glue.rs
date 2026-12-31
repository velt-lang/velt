//! The conversions to and from `any` that a shared instance cannot write out: their code
//! depends on the whole type (its `any` table, its members' checks), so the shared body
//! calls them through its dictionary, as `Glue::ToAny`/`ToAnyParam` and `Glue::FromAny` of
//! each concrete type. The bodies are what `make_dyn` and `any_to` write at a site of a
//! concrete type.

use velt_sema::hir::{self, TyId, TyKind};

use super::super::glue::Glue;
use super::super::operand::proj;
use super::super::{cint, ice, unit, FnLower, ScopeKind, Work};
use crate::vir::{self, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// `make_dyn` of `e` (of a type built from a placeholder, `cty`) as `ty`, in a shared
    /// instance: through `Glue::ToAny` of the concrete type.
    pub(in crate::lower) fn shape_to_dyn(
        &mut self,
        e: &hir::Expr,
        impl_index: u32,
        cty: TyId,
        ty: TyId,
    ) -> Operand {
        let any = self.cx.any_ty();
        if !self.cx.is_any_impl(impl_index) || ty != any {
            ice("a shared instance converts a value to an interface other than `any`");
        }
        let param = matches!(self.cx.kind(e.ty), TyKind::Param(_));
        let v = self.consume(e);
        if self.dead() {
            return unit();
        }
        let g = if param { Glue::ToAnyParam } else { Glue::ToAny };
        let vt = self.cx.ty(cty);
        let src = self.copy_to_temp(v, vt);
        let avt = self.cx.ty(any);
        let out = self.temp(avt);
        let args = vec![self.addr(Place::local(src)), self.addr(Place::local(out))];
        let f = self.cx.func_direct(Work::Glue(g, cty), self.mode);
        self.call(Callee::Func(f), args, None, false);
        // An owned temporary, as `make_dyn` gives: the consumer takes it (a `let`) or it is
        // dropped with the statement's temporaries; a plain local would read as borrowed.
        self.own_value(Operand::Copy(Place::local(out)), ty)
    }

    /// `any_to` of `a` (an `any`) as `ty`, a type built from a placeholder, in a shared
    /// instance: through `Glue::FromAny` of the concrete type.
    pub(in crate::lower) fn shape_any_to(&mut self, a: &hir::Expr, ty: TyId) -> Operand {
        let from = self.sub(a.ty);
        if from != self.cx.any_ty() {
            ice("a shared instance converts to its type argument from a type other than `any`");
        }
        let v = self.consume(a);
        let vt = self.cx.ty(ty);
        if self.dead() {
            return self.zero_value(vt);
        }
        let fvt = self.cx.ty(from);
        let src = self.copy_to_temp(v, fvt);
        let out = self.temp(vt);
        // What isn't of the type goes where one of the site's own conversions does.
        let err = self.cx.hir.types().one_error.map(|e| {
            let evt = self.cx.ty(e);
            (Place::local(self.temp(evt)), e)
        });
        let ea = match &err {
            Some((err, _)) => self.addr(err.clone()),
            None => cint(0, Ty::Ptr),
        };
        let args = vec![
            self.addr(Place::local(src)),
            self.addr(Place::local(out)),
            ea,
        ];
        let glue = match (self.cx.view_site(a.span), self.any_exact_args) {
            (true, true) => Glue::FromAnyViewKept,
            (false, true) => Glue::FromAnyKept,
            (true, false) => Glue::FromAnyView,
            (false, false) => Glue::FromAny,
        };
        let f = self.cx.func_direct(Work::Glue(glue, ty), self.mode);
        let ok = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        if let Some((err, e)) = err {
            let (good, refused) = (self.new_block(), self.new_block());
            self.branch(Operand::Copy(ok), good, refused);
            self.switch_to(refused);
            self.trap_error_reported(|lw| lw.route_error(Operand::Copy(err), e));
            self.switch_to(good);
        }
        self.own_value(Operand::Copy(Place::local(out)), ty)
    }

    /// `Glue::ToAny` / `ToAnyParam` of `ty`: `make_dyn` after its operand is evaluated.
    pub(in crate::lower) fn glue_to_any_body(
        &mut self,
        src: vir::Local,
        out: vir::Local,
        ty: TyId,
        g: Glue,
    ) {
        let outer = std::mem::replace(&mut self.cx.shapes.std_glue, true);
        let any = self.cx.any_ty();
        let imp = self
            .cx
            .hir
            .any_impl()
            .unwrap_or_else(|| ice("`any` without its impl"));
        let v = Operand::Copy(self.deref_param(src, ty));
        let dest = self.deref_param(out, any);
        self.push_scope(ScopeKind::Temps);
        let r = match g == Glue::ToAnyParam && self.any_unpacks(ty) {
            true => self.any_unpack(v, ty, any),
            false => self.value_to_dyn(v, ty, any, imp),
        };
        if !self.dead() {
            // The value goes to the caller: not dropped with this scope's temporaries.
            if let Operand::Copy(p) = &r {
                self.take_temp(p);
            }
            self.assign(dest, Rvalue::Use(r));
        }
        self.pop_scope();
        self.terminate(Terminator::Return(unit()));
        self.cx.shapes.std_glue = outer;
    }

    /// `Glue::FromAny` of `ty`: `any_to` of an `any` after it is evaluated; `false`, with the
    /// `TypeError` at `err`, where it isn't of the type and one error type is all's.
    pub(in crate::lower) fn glue_from_any_body(
        &mut self,
        [src, out, err]: [vir::Local; 3],
        (ty, glue): (TyId, Glue),
    ) {
        let one = self.cx.hir.types().one_error.map(|e| {
            let evt = self.cx.ty(e);
            let caught = self.new_local(evt, Some("threw".into()));
            let handler = self.new_block();
            self.push_scope(ScopeKind::Try {
                handler,
                slot: caught,
                ty: e,
            });
            self.cast_routes = true;
            // (A view it makes converts its values where they are read, as a conversion written in
            // the shared body does: looking at them here too ran a getter twice.)
            self.cast_fail.written = true;
            (caught, handler, evt)
        });
        let outer = std::mem::replace(&mut self.cx.shapes.std_glue, true);
        let any = self.cx.any_ty();
        let av = self.cx.ty(any);
        let p = Place::local(self.temp(av));
        let v = Operand::Copy(self.deref_param(src, any));
        self.assign(p.clone(), Rvalue::Use(v));
        let dest = self.deref_param(out, ty);
        self.push_scope(ScopeKind::Temps);
        let r = match glue {
            Glue::FromAnyView => self.any_unbox_view(&p, any, ty),
            Glue::FromAnyKept => self.any_unbox_written(&p, ty),
            Glue::FromAnyViewKept => {
                self.part_unkept(&p, ty);
                self.any_unbox_view_kept(&p, ty)
            }
            _ => self.any_unbox(&p, any, ty),
        };
        if !self.dead() {
            // The value goes to the caller: not dropped with this scope's temporaries.
            if let Operand::Copy(p) = &r {
                self.take_temp(p);
            }
            self.assign(dest, Rvalue::Use(r));
        }
        self.pop_scope();
        if one.is_some() {
            self.scopes.pop();
        }
        let done = |b| Terminator::Return(Operand::Const(vir::Const::Bool(b), Ty::Bool));
        self.terminate(done(true));
        if let Some((caught, handler, evt)) = one {
            self.switch_to(handler);
            let to = proj(&Place::local(err), Proj::Deref(evt));
            self.assign(to, Rvalue::Use(Operand::Copy(Place::local(caught))));
            self.terminate(done(false));
        }
        self.cx.shapes.std_glue = outer;
    }

    /// The dictionary parameter of shared instance `def` (being built) described to debuggers
    /// as `$types`: an object whose one field, `types`, is the names of the concrete types
    /// (dict.rs `HEADER`), so a frame of shared code says which types it runs for.
    pub(in crate::lower) fn describe_dict(&mut self, def: velt_sema::hir::DefId, f: &hir::FnDef) {
        if self.cx.debug.is_none() {
            return;
        }
        let Some(&cur) = self.cx.shapes.current.last() else {
            return;
        };
        let Some(inst) = self.cx.shapes.insts.get(&cur) else {
            return;
        };
        let (Some(param), true) = (inst.param, inst.def == def && inst.targs == self.targs) else {
            return;
        };
        let Some(decl) = self.cx.locs.as_ref().and_then(|m| m.loc(f.span)) else {
            return;
        };
        let s = self.cx.intern(TyKind::Str);
        let names = self.cx.debug_ty(s);
        let obj = self
            .cx
            .new_agg("$types".into(), &[vir::Ty::Agg(vir::STR_AGG)]);
        let field = vir::DebugField {
            name: "types".into(),
            index: 0,
            ty: names,
        };
        let ty = self.cx.add_debug_ty(vir::DebugTy {
            key: 0,
            name: "$types".into(),
            kind: vir::DebugKind::Class {
                obj,
                fields: vec![field],
            },
        });
        self.locals[param.0 as usize].debug = Some(Box::new(vir::LocalDebug {
            decl,
            end: None,
            ty,
            by_ref: false,
            param: true,
        }));
    }
}
