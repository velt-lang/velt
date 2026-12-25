//! Where a field written after a `delete` comes among an object's keys. The order of the fields
//! is the object's own (key_order_word.rs); the keys its type lacks come after them, unless a
//! field was absent while one was there: `extraLate` (std/lang/hooks/extra_keys.velt) notes that
//! it was written after them.

use velt_sema::hir::TyId;

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Before the `AnySet` slot writes field `i` of the object of type `ty` at `vp`: whether it is
    /// there, where that says which place it gets among the object's extra keys.
    pub(super) fn late_before_write(&mut self, vp: &Place, ty: TyId, i: u32) -> Option<Operand> {
        if self.cx.is_class(ty) || self.cx.extras_slot(ty).is_none() {
            return None;
        }
        self.optional_there(vp, ty, i)
    }

    /// After that write of the field named `key`: one that was absent comes after the extra keys
    /// the object has. The order of the keys a source object holds is its own.
    pub(super) fn late_written(
        &mut self,
        there: Option<Operand>,
        key: vir::Local,
        (vp, ty): (&Place, TyId),
    ) {
        let Some(there) = there else {
            return;
        };
        let Some(ep) = self.extras_place(vp, ty) else {
            return;
        };
        let (late, some, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(there, done, late);
        self.switch_to(late);
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        self.extras_source(e.clone(), done, |_, _, _| {});
        let has = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let has = self.rvalue_temp(Ty::Bool, has);
        self.branch(has, some, done);
        self.switch_to(some);
        let str_ = self.cx.str_ty();
        let k = ty::Str::shared(self.deref_param(key, str_));
        self.push_scope(ScopeKind::Block);
        hooks::extra_late(self, Construct::ExtraKeys, ty::ExtraKeys::arg(e), k).emit(self);
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
    }
}
