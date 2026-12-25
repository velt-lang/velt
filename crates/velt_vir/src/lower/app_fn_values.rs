//! The app's declared functions whose values the program takes, in a program that installs values
//! on the workers (#5423): each worker's copy of module state tells std's table of function
//! properties which they are (std/lang/hooks/fn_props_late.velt), and a worker that reads one of
//! their properties the program changed since gets a `TypeError` where it reads.

use velt_sema::hir;

use super::hook_calls::{self as hooks, ty, HookTy};
use super::record::{self, Say as _};
use super::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Rvalue, Ty};

/// A member slot's status for a property a worker can't read: the program changed it after the
/// worker's copy was made.
pub(super) const ST_FN_CHANGED: i128 = 5;
/// What the `TypeError` says before and after the property's name.
pub(super) const CHANGED_READ: (&str, &str) = (
    "Cannot read property '",
    "' of a function in a worker: it was changed after installOnWorkers copied it, and each worker has its own copy",
);

impl FnLower<'_, '_> {
    /// Tells std's table of function properties which functions' properties are the app's, as a
    /// worker's copy of module state is made (std/lang/hooks/fn_props_late.velt). Built after
    /// every other function, so each value the program takes of one is known.
    pub(super) fn own_fn_values(&mut self) {
        let live = self.cx.std_hook_live(velt_common::std_hook!(fn_prop_owned));
        let demanded = (self.cx.hir.hooks_demanded())
            .contains(velt_common::std_hooks::hook_index::fn_prop_owned);
        if !self.cx.boxing.any_writes.get() || !demanded || live.is_none() {
            return;
        }
        for f in self.cx.app_fn_values.clone() {
            let code = super::cfunc(vir::FuncId(f));
            let code = self.rvalue_temp(Ty::U64, Rvalue::Cast(code, Ty::U64));
            hooks::fn_prop_owned(self, hooks::Construct::FnProps, ty::U64::arg(code)).emit(self);
        }
    }

    /// Does the program install values on the workers?
    pub(super) fn installs_values(&self) -> bool {
        let install = velt_common::std_hook!(sched_isolate_ask);
        self.cx.std_hook_if_loaded(install).is_some()
    }

    /// After a read or a call of the property at address `key` answered `st`: the `TypeError` for
    /// [`ST_FN_CHANGED`], thrown to a `catch` of this function that takes it.
    pub(super) fn fn_changed_check(&mut self, st: &Operand, key: &Operand) {
        if !self.installs_values() || !self.cx.boxing.any_writes.get() {
            return;
        }
        let changed = cint(ST_FN_CHANGED, Ty::U8);
        let changed = Rvalue::Binary(BinOp::Eq, st.clone(), changed);
        let changed = self.rvalue_temp(Ty::Bool, changed);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(changed, yes, no);
        self.switch_to(yes);
        self.type_error_key_fault(CHANGED_READ.0, key, CHANGED_READ.1);
        self.switch_to(no);
    }
}

impl Cx<'_> {
    /// The program takes the value of declared function `d`, whose code is `f`.
    pub(super) fn note_fn_value(&mut self, d: hir::DefId, f: vir::FuncId) {
        if self.hir.module_state_fn(d) {
            record::named("app_fn_value", || f.say());
            self.app_fn_values.insert(f.0);
        }
    }
}
