//! The calls of std's hooks that may throw.

use velt_sema::hir::{self, TyId};

use super::Call;
use crate::lower::FnLower;
use crate::vir::{Callee, Operand};

impl<R> Call<R> {
    /// May the hook throw where every function's type says so (one error type for all): what its
    /// exact type said it never throws has nowhere to go here, and is uncaught.
    pub(in crate::lower) fn ends_by_throwing(&self, lw: &mut FnLower<'_, '_>) -> bool {
        self.error(lw).is_some()
    }

    /// The type of what such a hook throws.
    pub(in crate::lower) fn error(&self, lw: &mut FnLower<'_, '_>) -> Option<TyId> {
        lw.cx.hir.types().one_error?;
        match lw.cx.hir.def(self.def) {
            hir::Def::Fn(_) => lw.cx.call_sig(self.def, &self.targs).1,
            _ => None,
        }
    }

    /// The call of a hook that throws, its error going where one of a user call goes: to this
    /// function's `catch`, or on to its caller.
    pub(in crate::lower) fn emit_thrown(self, lw: &mut FnLower<'_, '_>) -> Operand {
        self.not_declared(lw);
        let (ret, throws) = lw.cx.call_sig(self.def, &self.targs);
        let f = lw.cx.func_for(self.def, self.targs);
        lw.finish_call(Callee::Func(f), self.argv, ret, throws)
    }

    /// The call of a hook that throws `ToString`'s `TypeError` (velt_common
    /// `std_hooks::text_faults`), as a user call: its owned result; the error goes where
    /// `frozen_fault` sends it.
    pub(in crate::lower) fn emit_fault(self, lw: &mut FnLower<'_, '_>) -> Operand {
        lw.frozen_fault(|lw| self.emit_thrown(lw))
    }
}
