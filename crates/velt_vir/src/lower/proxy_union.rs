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

use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue};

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
        for (v, m) in members {
            let fits = match self.cx.kind(m) {
                TyKind::Adt(class, args) if self.cx.is_class(m) => {
                    if !args.is_empty() {
                        continue;
                    }
                    Some(self.instance_test(&target, any, class))
                }
                _ => None,
            };
            let next = fits.map(|ok| {
                let (hit, next) = (self.new_block(), self.new_block());
                self.branch(ok, hit, next);
                self.switch_to(hit);
                next
            });
            let tagged = self.proxy_tag(data.clone());
            let vp = proj(out, Proj::Cast(self.cx.view(ty, v)));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(cint(v as i128, vir::Ty::U32)),
            );
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(tagged));
            self.goto(done);
            match next {
                Some(next) => self.switch_to(next),
                // An object type member takes any proxy: the members after it are not tried.
                None => break,
            }
        }
        if !self.dead() {
            self.goto(other);
        }
        self.switch_to(other);
    }

    /// `instanceof` (`PatKind::InstanceOf`) of `class` on the value at `place` of type `ty`:
    /// for an `any` holding a `Proxy` object, its target's class (module docs).
    pub(super) fn any_instance_test(&mut self, place: &Place, ty: TyId, class: DefId) -> Operand {
        // `instanceof Proxy` (std's own test) is of the `Proxy` object itself.
        let proxy = self.cx.boxing.proxy_class;
        let proxies = self.cx.boxing.proxies_anywhere && proxy.is_some_and(|d| d != class);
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
