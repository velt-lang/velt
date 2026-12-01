//! `arrayZeroed<T>(n)` (hir_encodings.md): an array of `n` zero numbers, its buffer zeroed by the
//! allocator where that is cheaper than a memset (#2196 track K).

use velt_sema::hir::TyId;

use super::max_elems;
use crate::lower::{cint, FnLower, Work};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// The bytes from which `arrayZeroed` takes std's zeroed allocation in a build with std's heap
/// hooks ([`FnLower::zeroed`]): a block that large comes fresh from the system, already zero.
const ZEROED_BY_HOOK: i128 = 1 << 20;

impl FnLower<'_, '_> {
    /// `arrayZeroed<T>(n)`: as [`Self::with_capacity`] of `n`, with every element 0 and the length
    /// `n`. The allocation and a memset, except a buffer of more than [`ZEROED_BY_HOOK`] bytes in
    /// a build with std's heap hooks: std's zeroed allocation (the lowered hook
    /// `heapAllocZeroed`, mimalloc's `mi_zalloc`), whose fresh pages are already zero and stay
    /// untouched until written. Smaller blocks are reused ones a memset is cheapest for (16 bytes:
    /// `mi_zalloc` costs 18 instructions more than the allocation and two stores). Without the
    /// hooks the runtime's allocation, which the debug allocator checks and counts.
    pub(in crate::lower) fn zeroed(&mut self, n: Operand, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let elem = self.elem_ty(ty);
        let data = self.temp(Ty::Ptr);
        self.assign(Place::local(data), Rvalue::Use(cint(0, Ty::Ptr)));
        let (stride, align) = self.stride(elem);
        let limit = cint(i128::from(max_elems(stride)), Ty::U64);
        let less = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, n.clone(), cint(1, Ty::U64)),
        );
        let fits = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, less, limit));
        let (alloc_bb, other, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(fits, alloc_bb, other);
        self.switch_to(other);
        let empty = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, n.clone(), cint(0, Ty::U64)),
        );
        let over = self.new_block();
        self.branch(empty, join, over);
        self.switch_to(over);
        let f = self.cx.func(Work::ArrayTooLong);
        self.call(vir::Callee::Func(f), vec![], None, false);
        self.terminate(vir::Terminator::Unreachable);
        self.switch_to(alloc_bb);
        let size = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, n.clone(), cint(stride as i128, Ty::U64)),
        );
        if self.cx.heap_hooks {
            let large = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Gt, size.clone(), cint(ZEROED_BY_HOOK, Ty::U64)),
            );
            let (hook_bb, set_bb) = (self.new_block(), self.new_block());
            self.branch(large, hook_bb, set_bb);
            self.switch_to(hook_bb);
            let def = self.cx.std_hook(velt_common::std_hook!(heap_alloc_zeroed));
            let args = vec![size.clone(), cint(align as i128, Ty::U64)];
            let at = self.call_std_hook(def, vec![], args);
            let p = self.cast_to(at, Ty::U64, Ty::Ptr);
            self.assign(Place::local(data), Rvalue::Use(p));
            self.goto(join);
            self.switch_to(set_bb);
        }
        let p = self.alloc_elems(n.clone(), elem);
        self.mem_set(p.clone(), cint(0, Ty::U8), size);
        self.assign(Place::local(data), Rvalue::Use(p));
        self.goto(join);
        self.switch_to(join);
        self.array_value(ty, Operand::Copy(Place::local(data)), n.clone(), n)
    }
}
