//! An object literal's method that uses `this` read as a value through `any` (#4678). Sema stores
//! such a method as a function in the literal's field that takes the object first
//! (velt_sema `literal_this.rs`); a call through `any` passes it (`any_call_body`'s slot method).
//! Read as a value (`o.m`, `Reflect.get(o, "m", r)`, a proxy's `get` trap forwarding to it), the
//! function alone would take its first argument as the object. `AnyGet` gives instead
//! std/lang/this_fn/literal_method.velt's `literalMethod(m, o)`, a `ThisFn`: a call through a proxy
//! or an `any` passes the object it reads the function from, and `call`, `apply` and `bind` take
//! it as an argument, as JavaScript's method value. A program that can't read such a method as a
//! value doesn't load the hook (velt_sema lazy_std `literal_method.rs`), and reads the function as
//! before.

use velt_sema::hir::{DefId, DynMemberKind, TyId};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::FnLower;
use crate::vir::{self, Operand, Place, Rvalue};

/// The hook (velt_common `std_hooks.rs`).
const LITERAL_METHOD: &str = velt_common::std_hook!(literal_method);

impl FnLower<'_, '_> {
    /// The fields of `d` (named `fields`) that hold an object literal's method using `this`: a
    /// method of the same name passes the object (#3773).
    pub(super) fn this_methods(&self, d: DefId, fields: &[String]) -> Vec<String> {
        (self.dyn_members_of(d).into_iter())
            .filter(|m| m.kind == DynMemberKind::Method && fields.contains(&m.name))
            .map(|m| m.name)
            .collect()
    }

    /// In the `AnyGet` slot of the object type `ty` (its value at `data`), for its field `i` of
    /// the function type `fty` holding a method that takes the object first: the method as a
    /// value into `out` (module docs). `false` when the program doesn't have the hook.
    pub(super) fn literal_method_into(
        &mut self,
        (data, ty): (vir::Local, TyId),
        (i, fty): (u32, TyId),
        out: &Place,
    ) -> bool {
        if self.cx.std_hook_if_loaded(LITERAL_METHOD).is_none() {
            return false;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let vp = self.any_value_place(data, ty);
        let fp = self.field_place(&vp, ty, i);
        let f = self.share_value(Operand::Copy(fp), fty);
        let m = Place::local(self.temp(avt));
        self.any_box_into(f, fty, &m);
        let o = self.share_value(Operand::Copy(vp), ty);
        let home = Place::local(self.temp(avt));
        self.any_box_into(o, ty, &home);
        let (ma, ha) = (self.addr(m), self.addr(home));
        let r = hooks::literal_method(self, ty::Any::moved(ma), ty::Any::moved(ha)).emit_std(self);
        self.assign(out.clone(), Rvalue::Use(r));
        true
    }
}
