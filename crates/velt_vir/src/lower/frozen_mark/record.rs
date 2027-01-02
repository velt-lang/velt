//! Records frozen through a view of them (#8282, std/lang/record/frozen.velt). `Object.freeze` takes no
//! `Record`, but a value of an object type may be a view of one: cast from what `JSON.parse` made.
//! `frozen_mark.rs` marks the record then; a write and a `delete` through `any` ask here.

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Rvalue, Ty};
use velt_sema::hir::{TyId, TyKind};

impl FnLower<'_, '_> {
    /// `Record<string, any>` in a program where one may be frozen through a view of it: it freezes
    /// something, and has such a type.
    pub(in crate::lower) fn frozen_record(&mut self) -> Option<TyId> {
        let hook =
            &velt_common::std_hooks::HOOKS[velt_common::std_hooks::hook_index::record_freeze];
        let freeze = self.cx.std_hook_if_loaded(hook.qualified())?;
        if self.cx.hir.freezable().is_empty() {
            return None;
        }
        let of = self.cx.fn_def(freeze).params.first()?.ty;
        let TyKind::Adt(d, _) = *self.cx.raw_kind(of) else {
            return None;
        };
        let (key, any) = (self.cx.types.get(&TyKind::Str)?, self.cx.any_ty());
        self.cx.types.get(&TyKind::Adt(d, vec![key, any]))
    }

    /// Where the record of type `ty` at `data` is frozen, a write of the string key `key` through `any`
    /// goes on with `refused`, which ends its block: with `true` for a key it has. The mark is asked
    /// first, in place: every other record written pays only for that.
    pub(in crate::lower) fn when_record_frozen(
        &mut self,
        (data, key): (crate::vir::Local, crate::vir::Local),
        ty: TyId,
        refused: impl Fn(&mut Self, bool),
    ) {
        if self.frozen_record() != Some(ty) {
            return;
        }
        let any = self.cx.any_ty();
        let this = ty::Record::arg(self.any_this(data, ty));
        let is = hooks::record_is_frozen(self, [any], this).emit(self).op();
        let (frozen, next) = (self.new_block(), self.new_block());
        self.branch(is, frozen, next);
        self.switch_to(frozen);
        let this = ty::Record::arg(self.any_this(data, ty));
        let key = ty::Str::arg(Operand::Copy(Place::local(key)));
        let what = hooks::record_frozen_key(self, [any], this, key).emit(self);
        let has = Rvalue::Binary(BinOp::Eq, what.op(), cint(1, Ty::U8));
        let has = self.rvalue_temp(Ty::Bool, has);
        let (had, added) = (self.new_block(), self.new_block());
        self.branch(has, had, added);
        self.switch_to(had);
        refused(self, true);
        self.switch_to(added);
        refused(self, false);
        self.switch_to(next);
    }
}
