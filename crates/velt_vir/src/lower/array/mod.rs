//! Arrays `T[]` = `{ data: ptr, len: u64, cap: u64 }` with elements at `data + i * size(T)`
//! (aggregate sizes are multiples of their alignment, so size is the stride). An empty array
//! has a null buffer and `cap == 0`; buffers come from `velt_heap_alloc` and grow by amortized
//! doubling (the shared `ArrayGrow` helper, starting at 4). A buffer has its element's
//! alignment, and `LINE_ALIGN` when the element's size is a multiple of 64 bytes, so each element
//! of such an array is whole cache lines ([`FnLower::stride`]). `cap == 0` with elements is a
//! buffer the array does not own, which nothing may write, grow or free. There are two: a
//! module constant table's read-only data (`table_read` in `expr.rs`), seen only by the code
//! that reads an element, the length or iterates; and memory at an address (the std-only
//! `addressArray`, docs/internals/design/intrinsics.md "Memory at an address"), which is a value:
//! it is passed, transferred to other tasks and dropped ([`FnLower::free_buffer`] frees nothing
//! when `cap == 0`, and a copy sizes from `len` and owns its buffer). What keeps that one sound
//! is not here: std hands it out only inside a `shared<T[]>`, which sema refuses to write or
//! grow. Such an array can have an owner (`addressArrayOwned`): `cap` is then the address of
//! the owner's block with the top bit set ([`OWNER`]), and `free_buffer` calls the function in
//! the block's first word with the block instead of freeing. Indexing is bounds-checked
//! (the `Oob` helper panics with `index out of bounds: the len is L but the index is I`).
//! A buffer holds at most [`crate::MAX_ARRAY_LEN`] bytes, so an array at most that many
//! elements (fewer of larger ones, [`max_elems`]) and a byte size never wraps. It is checked where
//! a length is chosen, off the hot paths: a capacity (`with_capacity`, in its test for an empty
//! one), `reserve`'s growth, an array from native code (`adopt_array`), and doubling, where
//! `velt_heap_realloc` refuses the buffer (so `ArrayGrow`, inlined into every `push`, stays as
//! small as it was; zero-sized elements, which never reach it, are checked at the call).
//! `alloc_elems` itself does not check: its other callers copy an array (a clone, a pattern's
//! rest), whose length is within the limit already, or build a literal.

mod builtins;
mod clear;
mod ops;
mod past_end;
mod spread_param;
mod zeroed;

/// The top bit of `cap`: the buffer is not the array's, and the rest of `cap` is the address of
/// its owner's block (`addressArrayOwned`). A capacity is never that large ([`crate::MAX_ARRAY_LEN`]).
pub(super) const OWNER: u64 = 1 << 63;

/// A cache line, in bytes, on most CPUs: elements whose size is a multiple of it are whole lines.
const LINE: u32 = 64;
/// The alignment of buffers of whole-line elements: Apple's CPUs have 128-byte lines, and other
/// CPUs fetch 64-byte lines in aligned pairs, so a 128-byte element is one fetch either way.
const LINE_ALIGN: u32 = 128;

/// The alignment of an array buffer whose elements have this size and alignment.
pub(crate) fn buffer_align(size: u32, align: u32) -> u32 {
    if size >= LINE && size.is_multiple_of(LINE) {
        align.max(LINE_ALIGN)
    } else {
        align
    }
}

use velt_sema::hir::{self, TyId, TyKind};

use super::operand::proj;
use super::rt::Rt;
use super::{cint, ice, unit, FnLower, Work};
use crate::vir::{self, BinOp, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The most elements a buffer of `stride`-byte elements holds: as many as fit in
/// [`crate::MAX_ARRAY_LEN`] bytes (all of them for zero-sized elements).
pub(super) fn max_elems(stride: u32) -> u64 {
    match stride {
        0 => crate::MAX_ARRAY_LEN,
        s => crate::MAX_ARRAY_LEN / u64::from(s),
    }
}

impl FnLower<'_, '_> {
    /// Element type of the concrete array type `arr`.
    pub(super) fn elem_ty(&mut self, arr: TyId) -> TyId {
        match self.cx.kind(arr) {
            TyKind::Array(e) => e,
            k => ice(format_args!("array operation on {k:?}")),
        }
    }

    /// (size = stride, alignment of the buffer) of an element type: the element's alignment, or
    /// a cache line's when the element is whole cache lines (a node of a B-tree, a `[u16x8,
    /// u16x8, u16x8, u16x8]`), so that no element straddles a line it need not. Every
    /// allocation, growth and free of an array buffer takes its alignment from here.
    pub(super) fn stride(&mut self, elem: TyId) -> (u32, u32) {
        let vt = self.cx.ty(elem);
        let (size, align) = self.cx.size_align(vt);
        (size, buffer_align(size, align))
    }

    pub(super) fn arr_field(arr: &Place, n: u32) -> Operand {
        Operand::Copy(proj(arr, Proj::Field(n)))
    }

    /// The address of element `i` (a `u64` operand) of the array at `arr`, for a prefetch: no
    /// bounds check, and never dereferenced.
    pub(super) fn elem_addr(&mut self, arr: &Place, i: Operand, elem: TyId) -> Operand {
        let (stride, _) = self.stride(elem);
        let off = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, i, cint(stride as i128, Ty::U64)),
        );
        let data = Self::arr_field(arr, 0);
        self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, data, off))
    }

    /// Place of element `i` (a `u64` operand) of the array at `arr`; no bounds check.
    /// The LLVM backend's alias tags rely on this shape (velt_codegen_llvm `tbaa.rs`): a
    /// pointer from `ptradd` of a header's data field is only dereferenced as the element's own
    /// type, so a scalar read through it never reaches an array header.
    pub(super) fn elem_place(&mut self, arr: &Place, i: Operand, elem: TyId) -> Place {
        let (stride, _) = self.stride(elem);
        let off = match i {
            Operand::Const(vir::Const::Int(v), _) => cint(v.get() * stride as i128, Ty::U64),
            i => self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Mul, i, cint(stride as i128, Ty::U64)),
            ),
        };
        let data = Self::arr_field(arr, 0);
        let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, data, off));
        let vt = self.cx.ty(elem);
        let Operand::Copy(pp) = ptr else {
            ice("pointer temp")
        };
        proj(&pp, Proj::Deref(vt))
    }

    /// Bounds-checked element place; `i` has VIR int type `ity`.
    pub(super) fn elem_place_checked(
        &mut self,
        arr: &Place,
        arr_ty: TyId,
        i: Operand,
        ity: Ty,
    ) -> Place {
        self.elem_place_checked_or(arr, arr_ty, i, ity, None)
    }

    /// The range error of index `i` (of type `ity`) past the length `len` of the array `arr`; `set`: a
    /// store.
    pub(super) fn out_of_bounds(
        &mut self,
        arr: &Place,
        arr_ty: TyId,
        (i, ity): (Operand, Ty),
        len: Operand,
        set: bool,
    ) {
        let signed = ity.is_signed();
        let shown = if signed {
            self.cast_to(i, ity, Ty::I64)
        } else {
            self.cast_to(i, ity, Ty::U64)
        };
        let at = self.panic_at();
        // An array that may be the `undefined` box: the out-of-line helper tells it, with
        // Node's `TypeError` naming the index (undefined_array.rs); the in-bounds path is the same.
        let (f, args) = match self.cx.may_be_undefined_array(arr_ty) {
            true => {
                let p = self.addr(arr.clone());
                (
                    self.cx.func(Work::UndefinedIndex(signed, set)),
                    vec![p, len, shown, at],
                )
            }
            false => (self.cx.func(Work::Oob(signed)), vec![len, shown, at]),
        };
        self.call(vir::Callee::Func(f), args, None, false);
        self.terminate(vir::Terminator::Unreachable);
    }

    /// [`Self::elem_place_checked`], where an index equal to the length goes to `at_len`
    /// (when given) instead of panicking: tested on the out-of-bounds path only, so a store
    /// inside the array tests nothing more (#1526's write at the length).
    pub(super) fn elem_place_checked_or(
        &mut self,
        arr: &Place,
        arr_ty: TyId,
        i: Operand,
        ity: Ty,
        at_len: Option<vir::BlockId>,
    ) -> Place {
        let elem = self.elem_ty(arr_ty);
        let iu = self.cast_to(i.clone(), ity, Ty::U64);
        let iu = self.rvalue_temp(Ty::U64, Rvalue::Use(iu));
        let len = self.rvalue_temp(Ty::U64, Rvalue::Use(Self::arr_field(arr, 1)));
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, iu.clone(), len.clone()));
        self.note_view_check(&ok);
        let ok_bb = self.new_block();
        let oob_bb = self.new_block();
        self.branch(ok, ok_bb, oob_bb);
        self.switch_to(oob_bb);
        if let Some(at_len) = at_len {
            let eq = Rvalue::Binary(BinOp::Eq, iu.clone(), len.clone());
            let eq = self.rvalue_temp(Ty::Bool, eq);
            let past = self.new_block();
            self.branch(eq, at_len, past);
            self.switch_to(past);
        }
        // (An unsigned index is shown as it was tested.)
        let shown = if ity.is_signed() {
            (i, ity)
        } else {
            (iu.clone(), Ty::U64)
        };
        self.out_of_bounds(arr, arr_ty, shown, len, at_len.is_some());
        self.switch_to(ok_bb);
        self.elem_place(arr, iu, elem)
    }

    /// Panic with [`crate::ARRAY_LEN_MESSAGE`] unless an array of `stride`-byte elements may
    /// hold `n` (a `u64` operand) of them ([`max_elems`]).
    pub(super) fn check_len(&mut self, n: Operand, stride: u32) {
        let limit = cint(i128::from(max_elems(stride)), Ty::U64);
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, n, limit));
        let (fits, over) = (self.new_block(), self.new_block());
        self.branch(ok, fits, over);
        self.switch_to(over);
        let f = self.cx.func(Work::ArrayTooLong);
        self.call(vir::Callee::Func(f), vec![], None, false);
        self.terminate(Terminator::Unreachable);
        self.switch_to(fits);
    }

    /// A fresh heap buffer for `n` (operand, u64) elements: within [`max_elems`] (the caller
    /// checked it, or copies an array's length).
    fn alloc_elems(&mut self, n: Operand, elem: TyId) -> Operand {
        let (stride, align) = self.stride(elem);
        let size = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, n, cint(stride as i128, Ty::U64)),
        );
        let p = self.temp(Ty::Ptr);
        self.call_rt(
            Rt::Alloc,
            vec![size, cint(align as i128, Ty::U64)],
            Some(Place::local(p)),
        );
        Operand::Copy(Place::local(p))
    }

    /// Array value `{ data, len, cap }` registered as an owned temp of concrete type `ty`.
    pub(super) fn array_value(
        &mut self,
        ty: TyId,
        data: Operand,
        len: Operand,
        cap: Operand,
    ) -> Operand {
        let a = self.cx.array_agg();
        let t = self.temp(Ty::Agg(a));
        self.assign(Place::local(t), Rvalue::Aggregate(a, vec![data, len, cap]));
        self.own_array(t, ty)
    }

    /// The inline array header in temp `t` as an owned value of type `ty` (boxed when `ty` is),
    /// registered for dropping.
    pub(super) fn own_array(&mut self, t: Local, ty: TyId) -> Operand {
        if self.cx.boxed(ty) {
            let v = self.box_value(Operand::Copy(Place::local(t)), ty);
            return self.own_value(v, ty);
        }
        self.own_temp(t, ty);
        Operand::Copy(Place::local(t))
    }

    /// An inline array header (unregistered temp) with room for and length `n` (elements
    /// unset) of element type `elem`.
    pub(super) fn inline_array_with_len(&mut self, n: Operand, elem: TyId) -> Local {
        let data = self.alloc_elems(n.clone(), elem);
        let a = self.cx.array_agg();
        let t = self.temp(Ty::Agg(a));
        self.assign(
            Place::local(t),
            Rvalue::Aggregate(a, vec![data, n.clone(), n]),
        );
        t
    }

    pub(super) fn array_lit(&mut self, es: &[hir::Expr], ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let elem = self.elem_ty(ty);
        self.cycle_safepoint_literal(ty);
        let vals = self.consume_each(es);
        if self.dead() {
            return unit();
        }
        let n = cint(es.len() as i128, Ty::U64);
        if es.is_empty() {
            return self.array_value(ty, cint(0, Ty::Ptr), n.clone(), n);
        }
        let data = self.alloc_elems(n.clone(), elem);
        let a = self.cx.array_agg();
        let tmp = self.temp(Ty::Agg(a));
        self.assign(
            Place::local(tmp),
            Rvalue::Aggregate(a, vec![data.clone(), n.clone(), n.clone()]),
        );
        for (i, v) in vals.into_iter().enumerate() {
            let p = self.elem_place(&Place::local(tmp), cint(i as i128, Ty::U64), elem);
            self.store(p, v);
        }
        self.own_array(tmp, ty)
    }

    /// Free the buffer of the array at `arr` (if it has one); elements are not dropped.
    pub(super) fn free_buffer(&mut self, arr: &Place, elem: TyId) {
        let (stride, align) = self.stride(elem);
        let cap = Self::arr_field(arr, 2);
        // One test on the usual path: a capacity read as a signed number is positive for a
        // buffer of the array's own, 0 for none, and negative for one with an owner
        // (`addressArrayOwned`: the owner's block with the top bit set, [`OWNER`]).
        let signed = self.rvalue_temp(Ty::I64, Rvalue::Cast(cap.clone(), Ty::I64));
        let own = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, signed.clone(), cint(0, Ty::I64)),
        );
        let (free_bb, join) = (self.new_block(), self.new_block());
        // A program that makes no array with an owner (`Boxing::array_owners`) has no negative
        // capacity: its drops free a buffer of their own and do nothing else, which LLVM can
        // pair with the allocation and delete when the array never escapes (#4107).
        if self.cx.boxing.array_owners.get() {
            let other_bb = self.new_block();
            self.branch(own, free_bb, other_bb);
            self.switch_to(other_bb);
            let owned = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Lt, signed, cint(0, Ty::I64)),
            );
            let release_bb = self.new_block();
            self.branch(owned, release_bb, join);
            self.switch_to(release_bb);
            // The block's first word is the function to call with it.
            let block = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitXor, cap.clone(), cint(OWNER as i128, Ty::U64)),
            );
            let block = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(block, Ty::Ptr));
            let f = self.cx.func(Work::ArrayOwnerDrop);
            self.call(vir::Callee::Func(f), vec![block], None, false);
            self.goto(join);
        } else {
            self.branch(own, free_bb, join);
        }
        self.switch_to(free_bb);
        let size = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, cap, cint(stride as i128, Ty::U64)),
        );
        let args = vec![Self::arr_field(arr, 0), size, cint(align as i128, Ty::U64)];
        self.call_rt(Rt::Free, args, None);
        self.goto(join);
        self.switch_to(join);
    }

    /// Copy the `n` elements starting at index `from` of array `src` into the elements `0..n`
    /// of array `dst` (uninitialized): shares when `share`, else deep copies; one `MemCopyDyn`
    /// when elements own nothing.
    pub(super) fn copy_elems(
        &mut self,
        src: &Place,
        from: Operand,
        dst: &Place,
        n: Operand,
        elem: TyId,
        share: bool,
    ) {
        if !self.cx.needs_drop(elem) {
            let (stride, _) = self.stride(elem);
            let sp = self.elem_place(src, from, elem);
            let dp = self.elem_place(dst, cint(0, Ty::U64), elem);
            let bytes = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Mul, n, cint(stride as i128, Ty::U64)),
            );
            let (d, s) = (self.addr(dp), self.addr(sp));
            self.mem_copy_dyn(d, s, bytes, false);
            return;
        }
        // An uncounted object type that is not a class is copied when shared (`share_object`):
        // noting it would count every value of the type (each `u64[]`, for a `u64[][]`).
        let copied = self.cx.share_kind(elem) == super::boxing::ShareKind::Object
            && !self.cx.is_class(elem)
            && !self.cx.counted(elem);
        if share && !copied {
            // A class of elements (or in them) shared only here is counted too (else `ICE: a
            // shared type was not counted`, `const [, ...r] = a.xs` with `a` replaced while `r`
            // lives).
            self.cx.note_share(elem);
        }
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, n, |lw, k| {
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, k.clone(), from));
            let sp = lw.elem_place(src, i, elem);
            let dp = lw.elem_place(dst, k, elem);
            match share {
                true => lw.share_into(sp, dp, elem),
                false => lw.clone_into(sp, dp, elem),
            }
        });
    }

    /// `while (k < end) { body(k); k += 1 }` over a `u64` counter local.
    pub(super) fn count_loop(
        &mut self,
        k: Local,
        end: Operand,
        body: impl FnOnce(&mut Self, Operand),
    ) {
        let (cond_bb, body_bb, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(cond_bb);
        self.switch_to(cond_bb);
        let kv = Operand::Copy(Place::local(k));
        let more = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, kv.clone(), end));
        self.branch(more, body_bb, exit);
        self.switch_to(body_bb);
        body(self, kv.clone());
        let next = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, kv, cint(1, Ty::U64)));
        self.assign(Place::local(k), Rvalue::Use(next));
        self.goto(cond_bb);
        self.switch_to(exit);
    }
}

#[cfg(test)]
mod tests {
    use super::buffer_align;

    #[test]
    fn buffers_of_whole_cache_lines_are_line_aligned() {
        // A `[u16x8, u16x8, u16x8, u16x8]` (64 bytes, align 16) and a 128-byte element.
        assert_eq!(buffer_align(64, 16), 128);
        assert_eq!(buffer_align(128, 8), 128);
        // Anything else keeps its element's alignment.
        assert_eq!(buffer_align(8, 8), 8);
        assert_eq!(buffer_align(48, 16), 16);
        assert_eq!(buffer_align(96, 16), 16);
        assert_eq!(buffer_align(0, 1), 1);
    }
}
