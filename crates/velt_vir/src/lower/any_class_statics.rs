//! The static members of a class held as `any` (`const K: any = A; K.c`, #6381). A class's object
//! is a function value (velt_sema `ctor_objects.rs`) that holds no static field or method of the
//! class: those are globals and functions of their own. It keeps their names, though (the capture
//! `statics` of the closure std's `classObject` makes, class_object.velt), so the slots of its
//! `any` table tell such a member from any other key: `K.c`, `K.c = 9` and `delete K.c` stop with
//! the message that this is not supported yet, `"c" in K` is `true`, and `Object.keys(K)` of a
//! class with static fields stops. Without them a write would become a property of the object,
//! and the class would keep its value unseen. Another key is a property of the object, as it is of
//! any function (any_fn_props.rs).

use velt_sema::hir::{TyId, TyKind};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BlockId, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The address of the names of the static members of the class whose object `data` (of type
    /// `fty`) holds, and their bits; `None` for a type that is no class object's.
    pub(super) fn class_statics(
        &mut self,
        data: vir::Local,
        fty: TyId,
    ) -> Option<(Operand, Operand)> {
        let maker = match self.class_object_tag(fty).map(|t| self.cx.kind(t))? {
            TyKind::Bool => velt_common::std_hook!(class_object_statics),
            TyKind::Str => velt_common::std_hook!(class_object),
            _ => return None,
        };
        let def = self.prelude_closure(maker)?;
        let names = self.capture_field(def, "statics")?;
        let bits = self.capture_field(def, "bits")?;
        let vp = self.any_value_place(data, fty);
        let ea = self.cx.env_agg(def, &[]);
        let env = proj(&vp, Proj::Field(1));
        let held = |k| proj(&proj(&env, Proj::Deref(Ty::Agg(ea))), Proj::Field(k));
        let names = self.addr(held(names));
        Some((names, Operand::Copy(held(bits))))
    }

    /// Is `key` a static member of the class whose object `data` (of type `fty`) holds? The current
    /// block becomes the one where it is; returns the block where it is not. `None`, with nothing
    /// emitted, for a type that is no class object's.
    pub(super) fn on_class_static(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        fty: TyId,
    ) -> Option<BlockId> {
        let (names, bits) = self.class_statics(data, fty)?;
        let key = Operand::Copy(Place::local(key));
        let (names, bits, key) = (ty::Str::arg(names), ty::U64::arg(bits), ty::Str::arg(key));
        let is =
            self.fn_props_scoped(|lw| hooks::class_has_static(lw, names, bits, key).emit(lw).op());
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Use(is));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        Some(no)
    }

    /// Has the class whose object is of type `ty` static fields (which `Object.keys` lists)?
    pub(super) fn class_with_static_fields(&self, ty: TyId) -> bool {
        (self.class_object_tag(ty)).is_some_and(|t| matches!(self.cx.kind(t), TyKind::Bool))
    }
}
