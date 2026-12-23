//! Dropping elements of an array in place: `length = n` and std's `arrayTruncate` and
//! `arrayClearPair` (velt/lang/intrinsics). A `[Symbol.dispose]` run by an element's drop may read
//! or change the array (#5714). Where one may run (`Cx::drop_may_dispose`), the elements are taken
//! out first, into an array of their own, and dropped there: the array is what it will be after
//! the operation, and what the dispose does to it stays. Elsewhere they are dropped in place, and
//! the array keeps its buffer.
//!
//! An array emptied that way gets its buffer back after the drops, if it still has none: a list
//! that is emptied and filled again in every round allocates nothing (#6024). That writes to the
//! array when a dispose may have released what holds it, so only where it is sure to be there
//! still ([`FnLower::outlives_drops`]).

use velt_sema::hir::{self, TyId};

use super::super::async_fn::BoxHold;
use super::super::operand::proj;
use super::super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Are the arrays `args` still where they are once their elements have run a dispose? A
    /// method's `this` is: its caller holds it for the call (stabilize.rs). So is an array in a
    /// field of `this`; one in a box of its own, which the field may be given another in place
    /// of, is held here for the statement.
    pub(super) fn outlives_drops(&mut self, args: &[hir::Expr]) -> bool {
        use hir::ExprKind as K;
        let this = (self.cx.cur_def)
            .map(|d| self.cx.fn_def(d))
            .filter(|f| f.self_ty.is_some())
            .and_then(|f| f.params.first().map(|p| p.local));
        let is_this = |e: &hir::Expr| matches!(e.kind, K::Local(l, _) if Some(l) == this);
        let in_this = |e: &hir::Expr| matches!(&e.kind, K::Field { base, .. } if is_this(base));
        if !args.iter().all(|a| is_this(a) || in_this(a)) {
            return false;
        }
        for a in args {
            let ty = self.sub(a.ty);
            let elem = self.elem_ty(ty);
            if in_this(a) && self.cx.counted(ty) && self.cx.drop_may_dispose(elem) {
                let v = self.projection_base(a, BoxHold::No);
                let held = self.share_value(v, ty);
                self.own_value(held, ty);
            }
        }
        true
    }

    /// Drop elements `n..len` and set `len = n` (when `n < len`; module docs). `outlives`:
    /// `arr` is still there after the drops.
    pub(in crate::lower) fn truncate(
        &mut self,
        arr: &Place,
        elem: TyId,
        n: Operand,
        outlives: bool,
    ) {
        let len = self.rvalue_temp(Ty::U64, Rvalue::Use(Self::arr_field(arr, 1)));
        let shorter = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, n.clone(), len.clone()));
        let (cut_bb, join) = (self.new_block(), self.new_block());
        self.branch(shorter, cut_bb, join);
        self.switch_to(cut_bb);
        if self.cx.drop_may_dispose(elem) {
            let out = self.take_tail(arr, elem, n, len);
            self.drop_taken(&out, elem, arr, outlives);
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

    /// Drops the elements taken `out` of `arr`, and gives `arr` their buffer back when it
    /// `outlives` them and has none by then (module docs).
    fn drop_taken(&mut self, out: &Place, elem: TyId, arr: &Place, outlives: bool) {
        if !outlives {
            self.drop_array(out, elem);
            return;
        }
        self.drop_array_then(out, elem, |lw| {
            // A buffer of the array's own: a capacity is negative for one with an owner.
            let cap = lw.rvalue_temp(Ty::I64, Rvalue::Cast(Self::arr_field(out, 2), Ty::I64));
            let own = Rvalue::Binary(BinOp::Gt, cap, cint(0, Ty::I64));
            let own = lw.rvalue_temp(Ty::Bool, own);
            let (ask, len_bb) = (lw.new_block(), lw.new_block());
            let (back, free, join) = (lw.new_block(), lw.new_block(), lw.new_block());
            lw.branch(own, ask, free);
            lw.switch_to(ask);
            let none = |lw: &mut Self, field| {
                let is = Rvalue::Binary(BinOp::Eq, Self::arr_field(arr, field), cint(0, Ty::U64));
                lw.rvalue_temp(Ty::Bool, is)
            };
            let no_buffer = none(lw, 2);
            lw.branch(no_buffer, len_bb, free);
            lw.switch_to(len_bb);
            let empty = none(lw, 1);
            lw.branch(empty, back, free);
            lw.switch_to(back);
            let a = lw.cx.array_agg();
            let (data, cap) = (Self::arr_field(out, 0), Self::arr_field(out, 2));
            let emptied = Rvalue::Aggregate(a, vec![data, cint(0, Ty::U64), cap]);
            lw.assign(arr.clone(), emptied);
            lw.goto(join);
            lw.switch_to(free);
            lw.free_buffer(out, elem);
            lw.goto(join);
            lw.switch_to(join);
        });
    }

    /// `arr` moved into `out`, leaving it empty, without a buffer.
    fn take_all(&mut self, arr: &Place, out: &Place) {
        let a = self.cx.array_agg();
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(arr.clone())));
        let empty = vec![cint(0, Ty::Ptr), cint(0, Ty::U64), cint(0, Ty::U64)];
        self.assign(arr.clone(), Rvalue::Aggregate(a, empty));
    }

    /// `Intrinsic::ArrayClearPair`: both arrays emptied before an element of either is dropped,
    /// where a drop may run code of the program; else each keeps its buffer. `outlives`: both are
    /// still there after the drops.
    pub(super) fn clear_pair(&mut self, a: (&Place, TyId), b: (&Place, TyId), outlives: bool) {
        let elems = [a, b].map(|(p, t)| (p, self.elem_ty(t)));
        if !elems.iter().any(|&(_, e)| self.cx.drop_may_dispose(e)) {
            for (p, e) in elems {
                self.truncate(p, e, cint(0, Ty::U64), outlives);
            }
            return;
        }
        let agg = Ty::Agg(self.cx.array_agg());
        let taken = elems.map(|(p, e)| {
            let out = Place::local(self.temp(agg));
            self.take_all(p, &out);
            (out, e, p)
        });
        for (out, e, p) in taken {
            self.drop_taken(&out, e, p, outlives);
        }
    }
}
