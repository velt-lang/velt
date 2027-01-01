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

    /// What a write of the string key `key` through `any` is where the record of type `ty` at
    /// `data` is frozen (`recordFrozenKey`): 1 for a key it has, 2 for another, 0 where it isn't frozen.
    /// `None` in a program where none can be.
    pub(in crate::lower) fn record_frozen_key(
        &mut self,
        data: crate::vir::Local,
        key: crate::vir::Local,
        ty: TyId,
    ) -> Option<Operand> {
        if self.frozen_record()? != ty {
            return None;
        }
        let this = ty::Record::arg(self.any_this(data, ty));
        let key = ty::Str::arg(Operand::Copy(Place::local(key)));
        let any = self.cx.any_ty();
        let is = hooks::record_frozen_key(self, [any], this, key).emit(self);
        Some(is.op())
    }

    /// Goes on with `f`, which ends its block, where `is` ([`Self::record_frozen_key`]) is `what`.
    pub(in crate::lower) fn when_record_frozen(
        &mut self,
        is: &Operand,
        what: i128,
        f: impl FnOnce(&mut Self),
    ) {
        let hit = Rvalue::Binary(BinOp::Eq, is.clone(), cint(what, Ty::U8));
        let hit = Some(self.rvalue_temp(Ty::Bool, hit));
        self.unless_frozen(&hit, f);
    }
}
