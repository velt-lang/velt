//! `AnyTo` a union (any_unbox_slow.rs) of an `any` holding a `Proxy` object (proxy_typed.rs):
//! the tagged proxy as the first member that may hold one and that its target fits, a class
//! its target is an instance of or an object type, as the conversion to that member alone
//! gives (`proxy_unbox`). The proxy stays the same object, so `===` holds, as in Node (#5062),
//! where a view of it (any_view.rs) would be another object. A read-only array view of
//! `Pt[]` as `readonly (string | Pt)[]` converts its elements so (array_view.rs).
//!
//! `x instanceof C` of such an `any` asks the target ([`FnLower::any_instance_test`]), as
//! JavaScript does for a handler without a `getPrototypeOf` trap; so does sema's test of a
//! class member when it converts an `any` to a union.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::any::TAG_UNDEFINED;
use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, STR_AGG};

impl FnLower<'_, '_> {
    /// The `any` at `p` (descriptor `desc`) as the union `ty` of `n` variants when it holds a
    /// proxy (module docs): on a match the variant goes into `out` and on to `done`; otherwise
    /// the code goes on in the current block.
    pub(super) fn union_proxy(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        if !self.cx.has_proxies() {
            return;
        }
        let members: Vec<(u32, TyId)> = (0..n)
            .filter_map(|v| match self.cx.variant_tys(ty, v)[..] {
                [pt] if self.cx.proxiable(pt) => Some((v, pt)),
                _ => None,
            })
            .collect();
        if members.is_empty() {
            return;
        }
        let pt = self.proxy_table();
        let is = self.rvalue_temp(vir::Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, pt));
        let (yes, other) = (self.new_block(), self.new_block());
        self.branch(is, yes, other);
        self.switch_to(yes);
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let pty = self.cx.proxy_class_ty();
        let any = self.cx.any_ty();
        let target = self.proxy_hot_place(&data, pty, 0);
        // First a member of the target's own type (a generic class at its arguments too), then
        // a class the target is an instance of, or an object type whose required fields the
        // target has: what a plain object of the target's type would convert to, its literal
        // fields already tried (`union_literal_fields`). The target is read directly, so no
        // trap runs, as a cast runs none in JavaScript.
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        for &(v, m) in &members {
            let own = self.vtable_addr(VtableKey::Impl(imp, m));
            let td = Operand::Copy(proj(&target, Proj::Field(1)));
            let ok = self.rvalue_temp(vir::Ty::Bool, Rvalue::Binary(BinOp::Eq, td, own));
            self.proxy_member_if(ok, &data, ty, v, out, done);
        }
        for &(v, m) in &members {
            let ok = match self.cx.kind(m) {
                TyKind::Adt(class, args) if self.cx.is_class(m) => match args.is_empty() {
                    true => self.instance_test(&target, any, class),
                    false => continue,
                },
                TyKind::Adt(..) => self.target_has_fields(&target, m),
                _ => continue,
            };
            self.proxy_member_if(ok, &data, ty, v, out, done);
        }
        if !self.dead() {
            self.goto(other);
        }
        self.switch_to(other);
    }

    /// When `ok`: the tagged proxy `data` as variant `v` of the union `ty` into `out`, and on to
    /// `done`; otherwise on in the current block.
    fn proxy_member_if(
        &mut self,
        ok: Operand,
        data: &Operand,
        ty: TyId,
        v: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        let (hit, next) = (self.new_block(), self.new_block());
        self.branch(ok, hit, next);
        self.switch_to(hit);
        let tagged = self.proxy_tag(data.clone());
        let vp = proj(out, Proj::Cast(self.cx.view(ty, v)));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(v as i128, vir::Ty::U32)),
        );
        self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(tagged));
        self.goto(done);
        self.switch_to(next);
    }

    /// Does the `any` at `target` have every required field of the object type `m` (a read of
    /// it is not `undefined`)?
    fn target_has_fields(&mut self, target: &Place, m: TyId) -> Operand {
        let TyKind::Adt(d, _) = self.cx.kind(m) else {
            return Operand::Const(vir::Const::Bool(false), vir::Ty::Bool);
        };
        let names: Vec<String> = (self.cx.adt_def(d).fields.iter())
            .filter(|f| !f.optional)
            .map(|f| f.name.clone())
            .collect();
        let mut all = Operand::Const(vir::Const::Bool(true), vir::Ty::Bool);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let data = Operand::Copy(proj(target, Proj::Field(0)));
        let desc = Operand::Copy(proj(target, Proj::Field(1)));
        for name in names {
            let fp = Place::local(self.temp(avt));
            let s = self.str_lit(&name);
            let key = self.operand_addr(s, vir::Ty::Agg(STR_AGG));
            let at = self.addr(fp.clone());
            self.any_get_name(&data, &desc, &name, (key, at));
            let tag = self.any_tag_of(Operand::Copy(proj(&fp, Proj::Field(1))));
            let undef = cint(TAG_UNDEFINED as i128, vir::Ty::U64);
            let has = self.rvalue_temp(vir::Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, undef));
            self.drop_glue(fp, any);
            all = self.rvalue_temp(vir::Ty::Bool, Rvalue::Binary(BinOp::BitAnd, all, has));
        }
        all
    }

    /// `instanceof` (`PatKind::InstanceOf`) of `class` on the value at `place` of type `ty`:
    /// for an `any` holding a `Proxy` object, its target's class (module docs).
    pub(super) fn any_instance_test(&mut self, place: &Place, ty: TyId, class: DefId) -> Operand {
        // `instanceof Proxy` (std's own test) is of the `Proxy` object itself.
        let proxy = self.cx.boxing.proxy_class.get();
        let proxies = self.cx.boxing.proxies_anywhere.get() && proxy.is_some_and(|d| d != class);
        if !proxies || !self.cx.is_dynamic(ty) {
            return self.instance_test(place, ty, class);
        }
        let r = Place::local(self.temp(vir::Ty::Bool));
        let pt = self.proxy_table();
        let desc = Operand::Copy(proj(place, Proj::Field(1)));
        let is = self.rvalue_temp(vir::Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, pt));
        let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let data = Operand::Copy(proj(place, Proj::Field(0)));
        let pty = self.cx.proxy_class_ty();
        let target = self.proxy_hot_place(&data, pty, 0);
        let t = self.instance_test(&target, ty, class);
        self.assign(r.clone(), Rvalue::Use(t));
        self.goto(join);
        self.switch_to(no);
        let t = self.instance_test(place, ty, class);
        self.assign(r.clone(), Rvalue::Use(t));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(r)
    }
}
