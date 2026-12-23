//! Dropping elements of an array in place: `length = n` and std's `arrayTruncate` and
//! `arrayClearPair` (velt/lang/intrinsics). A `[Symbol.dispose]` run by an element's drop may read
//! or change the array (#5714). Where one may run (`Cx::drop_may_dispose`), the elements are taken
//! out first, into an array of their own, and dropped there: the array is what it will be after
//! the operation, and what the dispose does to it stays. Elsewhere they are dropped in place, and
//! the array keeps its buffer.

use velt_sema::hir::TyId;

use super::super::operand::proj;
use super::super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Drop elements `n..len` and set `len = n` (when `n < len`; module docs).
    pub(in crate::lower) fn truncate(&mut self, arr: &Place, elem: TyId, n: Operand) {
        let len = self.rvalue_temp(Ty::U64, Rvalue::Use(Self::arr_field(arr, 1)));
        let shorter = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, n.clone(), len.clone()));
        let (cut_bb, join) = (self.new_block(), self.new_block());
        self.branch(shorter, cut_bb, join);
        self.switch_to(cut_bb);
        if self.cx.drop_may_dispose(elem) {
            let out = self.take_tail(arr, elem, n, len);
            self.drop_array(&out, elem);
            self.goto(join);
            self.switch_to(join);
            return;
        }
        if self.cx.needs_drop(elem) {
            let k = self.temp(Ty::U64);
            self.assign(Place::local(k), Rvalue::Use(n.clone()));
            self.count_loop(k, len, |lw, k| {
                let p = lw.elem_place(arr, k, elem);
                lw.drop_glue(p, elem);
            });
        }
        self.assign(proj(arr, Proj::Field(1)), Rvalue::Use(n));
        self.goto(join);
        self.switch_to(join);
    }

    /// Elements `n..len` of `arr` moved into an array of their own (a local, not registered),
    /// `arr` keeping the first `n`: its whole buffer when `n` is 0.
    fn take_tail(&mut self, arr: &Place, elem: TyId, n: Operand, len: Operand) -> Place {
        let a = self.cx.array_agg();
        let out = Place::local(self.temp(Ty::Agg(a)));
        let all = Rvalue::Binary(BinOp::Eq, n.clone(), cint(0, Ty::U64));
        let all = self.rvalue_temp(Ty::Bool, all);
        let (whole, part, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(all, whole, part);
        self.switch_to(whole);
        self.take_all(arr, &out);
        self.goto(join);
        self.switch_to(part);
        let count = Rvalue::Binary(BinOp::Sub, len, n.clone());
        let count = self.rvalue_temp(Ty::U64, count);
        let data = self.alloc_elems(count.clone(), elem);
        let from = self.elem_addr(arr, n.clone(), elem);
        let (stride, _) = self.stride(elem);
        let bytes = Rvalue::Binary(BinOp::Mul, count.clone(), cint(stride as i128, Ty::U64));
        let bytes = self.rvalue_temp(Ty::U64, bytes);
        self.mem_copy_dyn(data.clone(), from, bytes, false);
        let parts = vec![data, count.clone(), count];
        self.assign(out.clone(), Rvalue::Aggregate(a, parts));
        self.assign(proj(arr, Proj::Field(1)), Rvalue::Use(n));
        self.goto(join);
        self.switch_to(join);
        out
    }

    /// `arr` moved into `out`, leaving it empty, without a buffer.
    fn take_all(&mut self, arr: &Place, out: &Place) {
        let a = self.cx.array_agg();
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(arr.clone())));
        let empty = vec![cint(0, Ty::Ptr), cint(0, Ty::U64), cint(0, Ty::U64)];
        self.assign(arr.clone(), Rvalue::Aggregate(a, empty));
    }

    /// `Intrinsic::ArrayClearPair`: both arrays emptied before an element of either is dropped,
    /// where a drop may run code of the program; else each keeps its buffer.
    pub(super) fn clear_pair(&mut self, a: (&Place, TyId), b: (&Place, TyId)) {
        let elems = [a, b].map(|(p, t)| (p, self.elem_ty(t)));
        if !elems.iter().any(|&(_, e)| self.cx.drop_may_dispose(e)) {
            for (p, e) in elems {
                self.truncate(p, e, cint(0, Ty::U64));
            }
            return;
        }
        let agg = Ty::Agg(self.cx.array_agg());
        let taken = elems.map(|(p, e)| {
            let out = Place::local(self.temp(agg));
            self.take_all(p, &out);
            (out, e)
        });
        for (out, e) in taken {
            self.drop_array(&out, e);
        }
    }
}
