//! A `T | null` (or `T | undefined`) never holds a view of a nothing (any_view.rs): a view on
//! its way into one becomes the option's own nothing (`WrapSome`), so testing and matching an
//! option is its own test alone. Sema may still read such an option as its payload where a
//! narrowing says it holds one (`const o: Foo | null = f` narrows `o` to `Foo` even when `f`
//! held `null!`): that read gives a view of `null` again (`or_null_view`), so a member read
//! is Node's `TypeError` and a test sees the nothing, never a null pointer read as a `Foo`.
//! The same holds for an option with a flag, of an interface or a union, whose value may hold
//! such a view (a class's `null!` given as an interface the class implements).

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::glue::VtableKey;
use super::FnLower;
use crate::vir::{Callee, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// `Intrinsic::HoldsNull` of `t`: is `t` a `T | null`, or a type whose values may be a view
    /// of a nothing (`null!`), which a `T | null` holds as its own?
    pub(super) fn holds_nothing(&mut self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Option(..))
            || self.holds_view(t)
            || self.parts_hold_view(t)
    }

    /// `Intrinsic::NullAs` of `ty`: the `null` of a type for which `HoldsNull` is true.
    pub(super) fn null_as(&mut self, ty: TyId) -> Operand {
        let t = self.sub(ty);
        if matches!(self.cx.kind(t), TyKind::Option(..)) {
            return self.none_value(t);
        }
        if self.holds_nothing(t) {
            let view = self.null_view_at(t);
            return self.own_value(view, t);
        }
        // Behind a `HoldsNull` test that is false here: never runs.
        self.panic_msg("ICE: null as a type without null");
        let vt = self.cx.ty(t);
        self.zero_value(vt)
    }

    /// Is `t` a pointer type that may hold a view, whose options this file keeps view-free?
    fn view_option_payload(&mut self, t: TyId) -> bool {
        self.holds_view(t) && self.cx.ty(t) == Ty::Ptr
    }

    /// `WrapSome` of the owned pointer `v` of type `inner` into the pointer-sized option `ty`:
    /// a view of a nothing becomes the option's nothing (its reference released). `None` where
    /// `inner` holds no view (the plain `WrapSome`).
    pub(super) fn wrap_some_view(&mut self, v: Operand, inner: TyId, ty: TyId) -> Option<Operand> {
        if self.dead() || self.cx.ty(ty) != Ty::Ptr || !self.view_option_payload(inner) {
            return None;
        }
        let vp = Place::local(self.temp(Ty::Ptr));
        self.assign(vp.clone(), Rvalue::Use(v));
        let nil = self.view_nothing(Operand::Copy(vp.clone()), true);
        let out = Place::local(self.temp(Ty::Ptr));
        let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(nil, yes, no);
        self.switch_to(yes);
        self.drop_glue(vp.clone(), inner);
        let none = self.none_value(ty);
        self.assign(out.clone(), Rvalue::Use(none));
        self.goto(join);
        self.switch_to(no);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(vp)));
        self.goto(join);
        self.switch_to(join);
        Some(self.own_value(Operand::Copy(out), ty))
    }

    /// [`Self::wrap_some_view`] of the payload `v` an `any` was converted to (any.rs `any_unbox`:
    /// the other nothing, `null` as a `T | undefined`, is a view of it), for a place nothing drops
    /// yet; `v` where there is none.
    pub(super) fn unboxed_some(&mut self, v: Operand, inner: TyId, ty: TyId) -> Operand {
        match self.wrap_some_view(v.clone(), inner, ty) {
            Some(Operand::Copy(p)) => {
                self.take_temp(&p);
                Operand::Copy(p)
            }
            some => some.unwrap_or(v),
        }
    }

    /// [`Self::wrap_some_view`] for an option with a flag: of an interface or a union, whose value
    /// `v` may hold a view of a nothing (a class's `null!` given as either), or the `undefined` of
    /// an unset field (undefined_union.rs) where the option has one.
    pub(super) fn wrap_some_nothing(
        &mut self,
        v: Operand,
        inner: TyId,
        ty: TyId,
    ) -> Option<Operand> {
        let undefined = matches!(self.cx.kind(ty), TyKind::Option(_, n) if n.has_undefined());
        let undefined = undefined && self.may_be_undefined(inner);
        if self.dead() || !(undefined || self.parts_hold_view(inner)) {
            return None;
        }
        let vt = self.cx.ty(inner);
        let vp = Place::local(self.copy_to_temp(v, vt));
        let nil = Place::local(self.temp(Ty::Bool));
        self.null_into(&nil, &vp, inner, true);
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(nil), yes, no);
        self.switch_to(yes);
        self.drop_glue(vp.clone(), inner);
        let none = self.undefined_nothing(ty);
        self.assign(out.clone(), Rvalue::Use(none));
        self.goto(join);
        self.switch_to(no);
        let some = self.build_agg(ty, vec![Self::ctrue(), Operand::Copy(vp)]);
        if let Operand::Copy(p) = &some {
            self.take_temp(&p.clone());
        }
        self.assign(out.clone(), Rvalue::Use(some));
        self.goto(join);
        self.switch_to(join);
        Some(self.own_value(Operand::Copy(out), ty))
    }

    /// Is `t` an interface or a union that may hold a view of a nothing, in a program whose own
    /// code writes one (`null!`)? Only there: a test of each such value costs time.
    pub(super) fn parts_hold_view(&mut self, t: TyId) -> bool {
        self.cx.hir.nothing_slots()
            && (self.nothing_impl(t).is_some()
                || self.nothing_table_type(t).is_some()
                || self.nothing_part(t).is_some())
    }

    /// The type whose glue the table of a view of a nothing behind the interface `t` has
    /// (glue/vtable.rs `VtableKey::Nothing`), once some literal nothing asked for that table
    /// (`note_nothing_iface`).
    fn nothing_table_type(&mut self, t: TyId) -> Option<TyId> {
        if !self.iface_holds_view(t) {
            return None;
        }
        self.cx.nothing_carrier().filter(|&c| self.holds_view(c))
    }

    /// In `AnyTo` of `a` to the interface `ty`, where `a` is a literal nothing (`null!`, `null as
    /// any`): from the next pass on interface values may hold a view of it, also where no class
    /// that implements the interface may (an object literal implements it, #5855).
    pub(super) fn note_nothing_iface(&mut self, a: &hir::Expr, ty: TyId) {
        let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
            return;
        };
        let nothing = matches!(expr.kind, hir::ExprKind::Lit(hir::Lit::Null));
        if !nothing || !self.cx.hir.nothing_slots() || !self.method_iface(ty) {
            return;
        }
        if self.nothing_impl(ty).is_none() {
            if let Some(carrier) = self.cx.nothing_carrier() {
                self.cx.note_proxy_target(carrier);
            }
        }
    }

    /// An implementation of the interface `t` by a class whose values may be a view of a nothing:
    /// what an interface value holding one has as its table.
    fn nothing_impl(&mut self, t: TyId) -> Option<(u32, TyId)> {
        if !self.iface_holds_view(t) {
            return None;
        }
        let TyKind::Dyn(iface, args) = self.cx.kind(t) else {
            return None;
        };
        let hir = self.cx.hir;
        (self.cx.impls_of(iface).iter()).find_map(|&i| {
            let imp = hir.imp(i);
            let fits = imp.generics == 0
                && self.cx.is_class(imp.ty)
                && imp.iface_args.len() == args.len()
                && (imp.iface_args.iter().zip(&args)).all(|(&a, &b)| self.cx.canon(a) == b);
            (fits && self.holds_view(imp.ty)).then_some((i, imp.ty))
        })
    }

    /// The first member of the union `t` that may be a view of a nothing, and its type.
    fn nothing_part(&mut self, t: TyId) -> Option<(u32, TyId)> {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return None;
        };
        if !self.cx.has_proxies() || !self.cx.is_union(t) {
            return None;
        }
        let n = self.cx.enum_def(d).variants.len() as u32;
        (0..n).find_map(|v| match self.cx.variant_tys(t, v).as_slice() {
            [m] => (self.holds_view(*m)
                || self.nothing_impl(*m).is_some()
                || self.nothing_table_type(*m).is_some())
            .then_some((v, *m)),
            _ => None,
        })
    }

    /// A new owned value of type `t` that is a view of `null`: a pointer that may be one, or an
    /// interface or a union holding one.
    pub(super) fn null_view_at(&mut self, t: TyId) -> Operand {
        let view = self.null_view();
        self.view_at(view, t)
    }

    /// In `AnyTo` to `ty`: when the `any` at `p` (owned) holds `null` or `undefined`, and `ty` is an
    /// interface or a union that may hold a view of it, that value into `out` and on to `done`.
    pub(super) fn any_nothing_part(
        &mut self,
        p: &Place,
        ty: TyId,
        out: &Place,
        done: crate::vir::BlockId,
    ) {
        if !self.parts_hold_view(ty) {
            return;
        }
        let view = Place::local(self.temp(Ty::Ptr));
        let made = self.new_block();
        self.any_nothing_view(p, &view, made);
        let rest = self.new_block();
        self.goto(rest);
        self.switch_to(made);
        let v = self.view_at(Operand::Copy(view), ty);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(rest);
    }

    /// The owned view `view` of a nothing as a value of type `t` (`null_view_at`).
    fn view_at(&mut self, view: Operand, t: TyId) -> Operand {
        if let Some((i, class)) = self.nothing_impl(t) {
            let v = self.value_to_dyn(view, class, t, i);
            // (The interface value is a temporary's; its owner is the caller's.)
            if let Operand::Copy(p) = &v {
                self.take_temp(&p.clone());
            }
            return v;
        }
        if let Some(carrier) = self.nothing_table_type(t) {
            let table = self.vtable_addr(VtableKey::Nothing(carrier));
            let v = self.build_agg(t, vec![view, table]);
            return self.take_owned(v);
        }
        match self.nothing_part(t) {
            Some((k, m)) => {
                let part = self.view_at(view, m);
                self.union_value(t, k, part, m)
            }
            None => view,
        }
    }

    /// Has the option of type `oty` at `opt`, whose payload of type `pty` an `UnwrapSome` is about
    /// to read, one? `None` where no nothing of it was a view of one (`wrap_some_view`). Asked
    /// before the payload is moved out, which clears the option.
    pub(super) fn payload_there(
        &mut self,
        opt: &Place,
        (pty, oty): (TyId, TyId),
    ) -> Option<Operand> {
        if self.dead() || pty == oty {
            return None;
        }
        let views = match self.view_option_payload(pty) {
            true => self.cx.view_fn().is_some(),
            false => self.parts_hold_view(pty),
        };
        views.then(|| self.option_is_some(opt, oty))
    }

    /// The payload `p` (of type `pty`) read out of an option where it is `there`
    /// (`payload_there`); its nothing, where a narrowing assumed a value, becomes a view of
    /// `null`, so what follows sees `null`. One moved out (`taken`: of a variable; or an owned
    /// temporary, `f()!`) takes the view as its own; the view for one read in place
    /// is owned by a slot of the frame's temporaries.
    pub(super) fn or_null_view(
        &mut self,
        p: Operand,
        there: Option<Operand>,
        pty: TyId,
        taken: bool,
    ) -> Operand {
        let Some(some) = there else {
            return p;
        };
        if self.dead() || !(self.view_option_payload(pty) || self.parts_hold_view(pty)) {
            return p;
        }
        let pending = matches!(&p, Operand::Copy(at) if self.take_temp(at));
        let owned = pending || taken;
        let vt = self.cx.ty(pty);
        let out = Place::local(self.temp(vt));
        self.assign(out.clone(), Rvalue::Use(p));
        // The view's owner: a `T | null` slot, whose drop releases it and skips its nothing.
        let owner = (!owned).then(|| {
            let opt = self.cx.intern(TyKind::Option(pty, Nothing::Null));
            let ot = self.cx.ty(opt);
            let slot = self.temp(ot);
            let none = self.none_value(opt);
            self.assign(Place::local(slot), Rvalue::Use(none));
            self.own_temp(slot, opt);
            (slot, opt)
        });
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(some, join, yes);
        self.switch_to(yes);
        let view = self.null_view_at(pty);
        self.assign(out.clone(), Rvalue::Use(view));
        if let Some((slot, opt)) = owner {
            let view = Operand::Copy(out.clone());
            let held = match self.cx.ty(opt) {
                Ty::Agg(a) => Rvalue::Aggregate(a, vec![Self::ctrue(), view]),
                _ => Rvalue::Use(view),
            };
            self.assign(Place::local(slot), held);
        }
        self.goto(join);
        self.switch_to(join);
        // What is moved out of a variable is nobody's yet: whoever consumes it takes it.
        if pending {
            self.own_place(out.clone(), pty);
        }
        Operand::Copy(out)
    }

    /// The place of the payload an `UnwrapSome` of `oty` (at the place `p`) names as a write's
    /// target (`ety`: its type there): no payload there stops with Node's `TypeError`, where
    /// a narrowing assumed a value.
    pub(super) fn unwrapped_place(&mut self, p: Place, oty: TyId, ety: TyId) -> Place {
        if ety == oty {
            return p;
        }
        let payload = self.some_payload(&p, oty);
        let Some(some) = self.payload_there(&p, (ety, oty)) else {
            return payload;
        };
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(some, ok, bad);
        self.switch_to(bad);
        self.panic_msg("TypeError: Cannot set properties of null");
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
        payload
    }

    /// Is `cond` a nothing test of a variable (sema's view chain: `IsNullish(l)`) whose type
    /// has no nothing and holds no view here? Then it is `false` with nothing to evaluate, and
    /// an `if` on it is its other branch (expr.rs), so the chain is the code it would be
    /// without the test.
    pub(super) fn no_view_test(&mut self, cond: &hir::Expr) -> bool {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::IsNullish | hir::Intrinsic::IsNull),
            args,
        } = &cond.kind
        else {
            return false;
        };
        let [arg] = args.as_slice() else {
            return false;
        };
        if !matches!(arg.kind, hir::ExprKind::Local(..)) {
            return false;
        }
        let t = self.sub(arg.ty);
        // A class instance, an object type or an interface (sema's `may_hold_nothing`), never a
        // union, whose members may hold a nothing of their own.
        let plain = match self.cx.kind(t) {
            TyKind::Adt(d, _) => matches!(
                self.cx.hir.def(d),
                hir::Def::Adt(a) if matches!(a.kind, hir::AdtKind::Class | hir::AdtKind::Anon)
            ),
            TyKind::Dyn(..) => true,
            _ => false,
        };
        plain && !self.cx.is_dynamic(t) && !self.holds_view(t) && !self.iface_holds_view(t)
    }

    /// A new view of `null`, tagged (any_view.rs `any_nothing_view`).
    pub(super) fn null_view(&mut self) -> Operand {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let p = Place::local(self.temp(avt));
        self.any_nothing_into(Nothing::Null, &p);
        let Some(view) = self.cx.view_fn() else {
            super::ice("a view of null without `Proxy`")
        };
        let f = self.cx.func_for_direct(view, vec![], self.mode);
        let arg = self.addr(p);
        let r = self.temp(Ty::Ptr);
        self.call(Callee::Func(f), vec![arg], Some(Place::local(r)), false);
        self.proxy_tag(Operand::Copy(Place::local(r)))
    }
}
