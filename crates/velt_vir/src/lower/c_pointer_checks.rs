//! The checks of pointer words that cross to and from C (`c_call.rs`, `c_thunk.rs`): a `Ptr` from
//! C that is NULL, an address too wide for a wasm32 pointer, and a NULL data pointer passed on.

use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Stops the program with `msg` when the pointer word `p` (a `Ptr`, from C) is NULL: C has no
    /// non-null pointer type, and a `Ptr<T>` holding 0 would read as `null` (#3094).
    pub(super) fn stop_if_null(&mut self, p: Operand, msg: &str) {
        let addr = self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64));
        let null = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, addr, cint(0, Ty::U64)));
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(null, bad, ok);
        self.switch_to(bad);
        self.panic_msg(msg);
        self.terminate(vir::Terminator::Unreachable);
        self.switch_to(ok);
    }

    /// Stops the program where `address` (a `usize`) has bits past the low 32: on wasm32 a
    /// pointer has 32, and the cast to one would make it another address, or NULL behind a
    /// `Ptr<T>` that is never NULL (`ptrFromAddress`, #3094).
    pub(super) fn stop_if_past_32_bits(&mut self, address: Operand) {
        let high = self.u64_op(BinOp::UShr, address, cint(32, Ty::U64));
        let past = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, high, cint(0, Ty::U64)));
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(past, bad, ok);
        self.switch_to(bad);
        self.panic_msg("Ptr: the address does not fit a pointer of this target (32 bits)");
        self.terminate(vir::Terminator::Unreachable);
        self.switch_to(ok);
    }

    /// `p`, or a dangling address aligned for any element (16) where it is null: an empty array
    /// literal holds a null data pointer, and C's `memcpy`, `memset` or `fwrite` given NULL is
    /// undefined behaviour even for a length of 0. No branch.
    pub(super) fn never_null(&mut self, p: Operand) -> Operand {
        let p = self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64));
        let null = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, p.clone(), cint(0, Ty::U64)),
        );
        let null = self.rvalue_temp(Ty::U64, Rvalue::Cast(null, Ty::U64));
        let dangling = self.u64_op(BinOp::Shl, null, cint(4, Ty::U64));
        let p = self.u64_op(BinOp::BitOr, p, dangling);
        self.rvalue_temp(Ty::Ptr, Rvalue::Cast(p, Ty::Ptr))
    }
}
