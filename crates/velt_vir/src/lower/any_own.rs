//! The fast path of `AnyTo` (any.rs `any_unbox`), shared with `Glue::AnyTrySet`
//! (any_try_set.rs): whether an `any` holds a value of the target type as it is, and the move of
//! that value out of it.

use velt_sema::hir::{TyId, TyKind};

use super::any::TAG_OBJECT;
use super::operand::proj;
use super::{cint, FnLower, VtableKey};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Whether the `any` at `p` (of type `from`) holds a `ty` of the target's own descriptor, or
    /// for a class without type arguments an instance of it or of a subclass: what `any_unbox`
    /// takes out as it is (`any_take_own`), converting nothing. For a type that is no union,
    /// option, string literal, `void` or dynamic type (`any_unbox` tests those otherwise).
    pub(super) fn any_holds_own(&mut self, p: &Place, from: TyId, ty: TyId) -> Operand {
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        match self.cx.kind(ty) {
            TyKind::Adt(..) => {
                self.cx.note_proxy_target(ty);
                self.cx.note_record_view(ty);
            }
            TyKind::Array(_) => self.cx.note_array_view(ty),
            TyKind::Tuple(_) => self.cx.note_tuple_view(ty),
            _ => {}
        }
        // A class without type arguments: an instance of it or of a subclass. A generic class
        // (`Box<number>`, `Map<string, string>`): the table of that very instantiation, since
        // its class id does not say what its type arguments are.
        let class = match self.cx.kind(ty) {
            TyKind::Adt(d, args) if self.cx.is_class(ty) && args.is_empty() => Some(d),
            _ => None,
        };
        match class {
            Some(class) => {
                // An instance of the class or of a subclass.
                let is_obj = self.any_tag_of(desc.clone());
                let obj = cint(TAG_OBJECT as i128, Ty::U64);
                let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, is_obj, obj));
                let (test_bb, no_bb, join) = (self.new_block(), self.new_block(), self.new_block());
                let r = Place::local(self.temp(Ty::Bool));
                self.branch(is_obj, test_bb, no_bb);
                self.switch_to(test_bb);
                let t = self.instance_test(p, from, class);
                self.assign(r.clone(), Rvalue::Use(t));
                self.goto(join);
                self.switch_to(no_bb);
                self.assign(
                    r.clone(),
                    Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
                );
                self.goto(join);
                self.switch_to(join);
                Operand::Copy(r)
            }
            // A program running no async code holds no promise, and can't build the table of
            // one (its glue is the executor's): the `any` is no promise, the test fails.
            None if matches!(self.cx.kind(ty), TyKind::Promise(..))
                && !self.cx.executor_loaded() =>
            {
                Operand::Const(Const::Bool(false), Ty::Bool)
            }
            None => {
                let imp = self.cx.hir.any_impl.unwrap_or(0);
                let want = self.vtable_addr(VtableKey::Impl(imp, ty));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want))
            }
        }
    }

    /// The `ty` the `any` at `p` holds, which `any_holds_own` found it does: taken out of it.
    pub(super) fn any_take_own(&mut self, p: &Place, ty: TyId) -> Operand {
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        if self.cx.is_class(ty) || self.cx.boxed(ty) {
            data
        } else {
            self.dyn_box_take(data, ty)
        }
    }
}
