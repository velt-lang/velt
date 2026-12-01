//! The async context's current frame (velt/async_context, hir_encodings.md "Async context"): one
//! word of thread-local storage (crate::tls), the frame object's pointer or 0 for the empty
//! context. `contextEnter` / `contextLeave` set it around `AsyncLocalStorage.run`'s call, and
//! `contextFrame` gives another reference to it. In a program that enters a context
//! (`Boxing::contexts`), every async function's state captures the frame current where it is
//! made, and its poll sets it for the poll and gives the previous one back before it returns
//! (async_fn `context_*`), so the word never crosses threads although a task does.

use velt_sema::hir::{self, Intrinsic, TyId};

use super::{ice, unit, FnLower};
use crate::tls::TlsCall;
use crate::vir::{Operand, Place, Rvalue, Ty};

/// The word's storage, named as a `ThreadLocal<u64>` constant of that name would be.
fn word() -> (u64, u32, u64) {
    (
        crate::tls::stable_id("velt/async_context::frame:U64"),
        64,
        0,
    )
}

impl FnLower<'_, '_> {
    pub(super) fn context_intrinsic(
        &mut self,
        i: Intrinsic,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        match (i, args) {
            (Intrinsic::ContextFrame, []) => {
                let w = self.context_get();
                let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(w, Ty::Ptr));
                let ty = self.sub(ty);
                // `run` reads the frame it extends: a program that enters a context reads it.
                self.cx.note_contexts(ty);
                let v = self.share_value(p, ty);
                let vt = self.cx.ty(ty);
                let tmp = self.temp(vt);
                self.assign(Place::local(tmp), Rvalue::Use(v));
                self.owned_result(Some(tmp), ty)
            }
            (Intrinsic::ContextEnter, [f]) => {
                let f = self.expr(f);
                let w = self.rvalue_temp(Ty::U64, Rvalue::Cast(f, Ty::U64));
                self.context_swap(w)
            }
            (Intrinsic::ContextLeave, [prev]) => {
                let prev = self.expr(prev);
                self.context_set(prev);
                unit()
            }
            _ => ice(format_args!(
                "intrinsic {i:?} called with {} arguments",
                args.len()
            )),
        }
    }

    /// The current frame's word.
    pub(super) fn context_get(&mut self) -> Operand {
        let (id, bits, init) = word();
        self.tls_call(TlsCall::Get { id, bits, init }, vec![])
    }

    /// The current frame's word becomes `w`.
    pub(super) fn context_set(&mut self, w: Operand) {
        let (id, bits, init) = word();
        self.tls_call(TlsCall::Set { id, bits, init }, vec![w]);
    }

    /// The current frame's word becomes `w`; the previous one.
    pub(super) fn context_swap(&mut self, w: Operand) -> Operand {
        let prev = self.context_get();
        let prev = self.rvalue_temp(Ty::U64, Rvalue::Use(prev));
        self.context_set(w);
        prev
    }
}
