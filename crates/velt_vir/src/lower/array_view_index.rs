//! Element access on a view type (array_view.rs): an index read or an assignment target,
//! with only the element it reaches brought up to date on a view. A view's own header has
//! length 0, so an index below the header's length is a plain array's element, reached as in
//! any array, and only past it is the view bit tested.

use velt_sema::hir::{self, TyId};

use super::array_view::ViewSync;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::work::Work;
use super::{cint, unit, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

/// What an element or a field is reached for; an assignment's target with its `view_writes_mark`.
#[derive(Clone, Copy)]
pub(super) enum Reach {
    Read,
    /// A target whose old value is read: on the way to the one stored to, or `x += 1`.
    Through(usize),
    /// The target of `place = value` itself: the old value is replaced unread.
    Store(usize),
}

impl Reach {
    fn mark(self) -> Option<usize> {
        match self {
            Reach::Read => None,
            Reach::Through(mark) | Reach::Store(mark) => Some(mark),
        }
    }

    fn sync(self, at: Operand) -> ViewSync {
        match self {
            Reach::Store(_) => ViewSync::Store(at),
            Reach::Read | Reach::Through(_) => ViewSync::Slots(vec![at]),
        }
    }
}

impl ViewSync {
    /// The one element the access reaches, where it reaches one.
    pub(super) fn one(&self) -> Option<&Operand> {
        match self {
            ViewSync::Store(i) => Some(i),
            ViewSync::Slots(at) if at.len() == 1 => at.first(),
            _ => None,
        }
    }
}

/// What `Work::ViewStoreAt` answers where it stored.
fn stored_mark() -> Operand {
    cint(i128::from(u64::MAX), Ty::U64)
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// `Work::ViewStoreAt` of the array type `t`.
    pub(super) fn build_view_store_at(cx: &'c mut Cx<'h>, t: TyId) -> vir::Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let e = lw.elem_ty(t);
        let vt = lw.cx.ty(e);
        let arr = lw.new_local(Ty::Ptr, Some("arr".into()));
        let i = lw.new_local(Ty::U64, Some("i".into()));
        // An aggregate element through a pointer to it, moved from there (`build_array_append`).
        let by_ptr = matches!(vt, Ty::Agg(_));
        let pt = if by_ptr { Ty::Ptr } else { vt };
        let v = lw.new_local(pt, Some("v".into()));
        let i = Operand::Copy(Place::local(i));
        let payload = lw.cx.payload_ty(t);
        let hdr = proj(&Place::local(arr), Proj::Deref(payload));
        let (_, vw) = lw.array_view_of_hdr(&hdr);
        let given = ty::Gen::moved(Operand::Copy(Place::local(v)));
        let (w, at) = (ty::ArrayView::arg(vw.clone()), ty::USize::arg(i.clone()));
        let ok = hooks::array_view_store(&mut lw, [e], w, at, given);
        let ok = ok.emit(&mut lw).op();
        let (stored, not) = (lw.new_block(), lw.new_block());
        lw.branch(ok, stored, not);
        lw.switch_to(stored);
        lw.terminate(vir::Terminator::Return(stored_mark()));
        lw.switch_to(not);
        let n = hooks::array_view_len(&mut lw, [e], ty::ArrayView::arg(vw));
        let n = n.emit(&mut lw).op();
        lw.terminate(vir::Terminator::Return(n));
        let sym = format!("_Gview_store_at_{}", lw.cx.type_symbol(t));
        let mut f = lw.finish(sym, vec![Ty::Ptr, Ty::U64, pt], Ty::U64);
        f.rare = true;
        f.inline = vir::Inline::Never;
        f
    }
}

impl FnLower<'_, '_> {
    /// [`ViewSync::Store`] of the view object `v` of elements `e`; `caught`: a `catch` of this
    /// function takes a `TypeError`.
    pub(super) fn view_store_sync(&mut self, v: Operand, e: TyId, i: Operand, caught: bool) {
        let (view, i) = (ty::ArrayView::arg(v.clone()), ty::USize::arg(i));
        if caught {
            let ok = hooks::array_view_check_set(self, [e], view, i);
            let ok = ok.emit(self).op();
            self.view_checked(v, e, ok, |_| {});
        } else {
            _ = hooks::array_view_sync_set(self, [e], view, i).emit(self);
        }
    }

    /// Field `index` of the struct or tuple of type `bty` at `bp`, as an assignment target (with
    /// `barrier`: its owner is written back or locked); `store`: the one stored to, whose old
    /// value a tuple view needn't read.
    pub(super) fn field_target(
        &mut self,
        bp: &Place,
        bty: TyId,
        index: u32,
        barrier: bool,
        store: bool,
    ) -> Place {
        if barrier {
            self.field_target_barrier(bp, bty, index);
        }
        if !store || !self.cx.tuple_view(bty) {
            return self.field_place(bp, bty, index);
        }
        let at = Operand::Const(vir::Const::Int(i128::from(index)), Ty::U64);
        let value = self.content_with(bp, bty, ViewSync::Store(at));
        proj(&value, Proj::Field(self.cx.vir_field(bty, index)))
    }

    /// The index operand `i` (of VIR type `ity`) as the `u64` the view helpers take.
    pub(super) fn view_index(&mut self, i: Operand, ity: Ty) -> Operand {
        let iu = self.cast_to(i, ity, Ty::U64);
        self.rvalue_temp(Ty::U64, Rvalue::Use(iu))
    }

    /// The target of the assignment being lowered is element `iu` of the view type `t`'s
    /// array, whose box pointer the last entry of `view_writes` since `mark` holds (when the
    /// barrier made one): only that element is written back.
    pub(super) fn view_write_at(&mut self, mark: usize, t: TyId, iu: Operand) {
        if let Some(w) = &mut self.view_writes {
            if w.len() == mark + 1 && w[mark].1 == t {
                w[mark].2 = Some(iu);
            }
        }
    }

    /// The contents of the array at `arr` of type `t` for a read (or, as `reach` says, an
    /// assignment target) of element `index`, whose value `given` may hold already: the index
    /// is evaluated first (as JavaScript does, so `v[i++]` too), then a view brings only that
    /// element up to date. Answers the index's value when it is evaluated here.
    pub(super) fn index_content(
        &mut self,
        arr: &Place,
        t: TyId,
        index: &hir::Expr,
        given: Option<Operand>,
        reach: Reach,
    ) -> (Place, Option<Operand>) {
        if !self.cx.array_view(t) {
            return (self.content(arr, t), given);
        }
        let i = match given {
            Some(i) => i,
            None => self.expr(index),
        };
        let ity = self.vty(index.ty);
        let iu = self.view_index(i.clone(), ity);
        if let Some(mark) = reach.mark() {
            self.view_write_at(mark, t, iu.clone());
        }
        let c = self.content_with(arr, t, reach.sync(iu));
        (c, Some(i))
    }

    /// The element `index` (whose value `given` may hold already) of the array at `arr` of type
    /// `t`, bounds-checked at `span`, as an assignment target.
    pub(super) fn index_target(
        &mut self,
        arr: &Place,
        t: TyId,
        index: &hir::Expr,
        given: Option<Operand>,
        reach: Reach,
        span: velt_common::Span,
    ) -> Place {
        let given = match self.cx.array_view(t) {
            true => Some(given.unwrap_or_else(|| self.expr(index))),
            false => given,
        };
        let prev = self.enter_span(span);
        let p = match self.view_index_elem(arr, t, index, given.clone(), reach) {
            Some(p) => p,
            None => {
                self.restore_loc(prev);
                let (arr, i) = self.index_content(arr, t, index, given, reach);
                let i = i.unwrap_or_else(|| self.expr(index));
                let ity = self.vty(index.ty);
                self.enter_span(span);
                self.elem_place_checked(&arr, t, i, ity)
            }
        };
        self.restore_loc(prev);
        p
    }

    /// The element `index` (whose value `given` may hold already) of the array at `arr` of the
    /// view type `t`, bounds-checked, for a read (or, as `reach` says, an assignment target); `None`
    /// for any other array type.
    /// A view's own header has length 0, so an index below the header's length is a plain
    /// array's element, reached as in any array; only past it is the view bit tested.
    pub(super) fn view_index_elem(
        &mut self,
        arr: &Place,
        t: TyId,
        index: &hir::Expr,
        given: Option<Operand>,
        reach: Reach,
    ) -> Option<Place> {
        if !self.cx.array_view(t) {
            return None;
        }
        let i = match given {
            Some(i) => i,
            None => self.expr(index),
        };
        let ity = self.vty(index.ty);
        let iu = self.view_index(i.clone(), ity);
        if let Some(mark) = reach.mark() {
            self.view_write_at(mark, t, iu.clone());
        }
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let base = self.retained_hop(arr, t);
        let hdr = proj(&base, Proj::Deref(payload));
        let len = Operand::Copy(proj(&hdr, Proj::Field(1)));
        let inb = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, iu.clone(), len));
        let ep = Place::local(self.temp(Ty::Ptr));
        let (fast, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.note_view_slow(&hdr, &inb);
        self.branch(inb, fast, slow);
        self.switch_to(fast);
        let p = self.elem_place(&hdr, iu.clone(), e);
        let a = self.addr(p);
        self.assign(ep.clone(), Rvalue::Use(a));
        self.goto(done);
        self.switch_to(slow);
        if reach.mark().is_some() {
            self.undefined_set_at(&hdr, t, i.clone(), ity);
        }
        let m = self.view_inline(hdr, t, reach.sync(iu));
        let p = self.elem_place_checked(&m, t, i, ity);
        let a = self.addr(p);
        self.assign(ep.clone(), Rvalue::Use(a));
        self.goto(done);
        self.switch_to(done);
        let vt = self.cx.ty(e);
        Some(proj(&ep, Proj::Deref(vt)))
    }

    /// `arr[i] = v` of the array at `arr` of the view type `t` (`mark`: the `view_writes` before its
    /// barrier), where `i` (of int type `ity`) may be its length: it grows by one, a view's original
    /// too. A view's mirror takes `v` as it is and converts no element for it, as JavaScript reads
    /// none; the write-back stores it. `to`: the assignment's place, its value, and whether the
    /// place is shared (`store_assigned`).
    pub(super) fn view_assign_at(
        &mut self,
        (arr, t, mark): (&Place, TyId, usize),
        (i, ity): (Operand, Ty),
        v: Operand,
        (place, value, shared): (&hir::Expr, &hir::Expr, bool),
    ) -> Operand {
        let iu = self.view_index(i.clone(), ity);
        self.view_write_at(mark, t, iu.clone());
        let prev = self.enter_span(place.span);
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let base = self.retained_hop(arr, t);
        let hdr = proj(&base, Proj::Deref(payload));
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(&hdr, Proj::Field(1)))),
        );
        let inb = Rvalue::Binary(BinOp::Lt, iu.clone(), len.clone());
        let inb = self.rvalue_temp(Ty::Bool, inb);
        let (fast, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.note_view_slow(&hdr, &inb);
        if let Operand::Copy(at) = &inb {
            self.view_loops.grows.insert(at.local);
        }
        self.branch(inb, fast, slow);
        self.switch_to(slow);
        let (is, _) = self.array_view_of_hdr(&hdr);
        let (view, plain) = (self.new_block(), self.new_block());
        let (past, append) = (self.new_block(), self.new_block());
        self.branch(is, view, plain);
        // One call for a view, so that a function storing elements stays small.
        self.switch_to(view);
        let n = Place::local(self.temp(Ty::U64));
        let given = self.elem_operand(t, v.clone());
        let f = self.cx.func(Work::ViewStoreAt(t));
        let at = self.addr(hdr.clone());
        let args = vec![at, iu.clone(), given];
        self.call(vir::Callee::Func(f), args, Some(n.clone()), false);
        let stored = Rvalue::Binary(BinOp::Eq, Operand::Copy(n.clone()), stored_mark());
        let stored = self.rvalue_temp(Ty::Bool, stored);
        self.branch(stored, done, past);
        // A plain array's store at its length: the append of a type without views, which
        // velt_opt's `append_versions` knows.
        self.switch_to(plain);
        self.assign(n.clone(), Rvalue::Use(len.clone()));
        let end = Rvalue::Binary(BinOp::Eq, iu.clone(), len);
        let end = self.rvalue_temp(Ty::Bool, end);
        self.branch(end, append, past);
        self.switch_to(append);
        self.array_append(hdr.clone(), t, v.clone());
        self.goto(done);
        self.switch_to(past);
        self.index_past(&hdr, t, Operand::Copy(n), (i, ity), true);

        self.switch_to(fast);
        self.restore_loc(prev);
        let p = self.elem_place(&hdr, iu, e);
        let drops = self.cx.needs_drop(e);
        self.store_assigned_absent(value, place, p, v, e, shared, drops);
        self.goto(done);
        self.switch_to(done);
        unit()
    }

    /// The element place of step `k` of a `for...of` over the array at `arr` of the view type
    /// `t` (`is`: whether it is a view, tested before the loop), entering `body` with it, or
    /// leaving to `exit` past the end. A plain array's step tests nothing more than any loop's;
    /// a view's (past its own header's length 0) syncs element `k` and reads the mirror.
    pub(super) fn view_step(
        &mut self,
        arr: &Place,
        t: TyId,
        k: Operand,
        is: Operand,
        body: vir::BlockId,
        exit: vir::BlockId,
    ) -> Place {
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let base = self.retained_hop(arr, t);
        let hdr = proj(&base, Proj::Deref(payload));
        let ep = Place::local(self.temp(Ty::Ptr));
        let len = Operand::Copy(proj(&hdr, Proj::Field(1)));
        let more = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, k.clone(), len));
        let (fast, slow, view, at) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.branch(more, fast, slow);
        self.switch_to(fast);
        let p = self.elem_place(&hdr, k.clone(), e);
        let a = self.addr(p);
        self.assign(ep.clone(), Rvalue::Use(a));
        self.goto(body);
        self.switch_to(slow);
        self.branch(is, view, exit);
        self.switch_to(view);
        let (_, v) = self.array_view_of_hdr(&hdr);
        match self.user_body && self.cast_error_caught() {
            true => self.view_check_at(v.clone(), e, k.clone()),
            false => {
                let (vw, slot) = (ty::ArrayView::arg(v.clone()), ty::USize::arg(k.clone()));
                _ = hooks::array_view_sync_at(self, [e], vw, slot).emit(self);
            }
        }
        let seen = self.view_field(&v, e, "seen");
        let mp = Place::local(self.copy_to_temp(Operand::Copy(seen), Ty::Ptr));
        let m = proj(&mp, Proj::Deref(payload));
        let len = Operand::Copy(proj(&m, Proj::Field(1)));
        let more = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, k.clone(), len));
        self.branch(more, at, exit);
        self.switch_to(at);
        let p = self.elem_place(&m, k, e);
        let a = self.addr(p);
        self.assign(ep.clone(), Rvalue::Use(a));
        self.goto(body);
        self.switch_to(body);
        let vt = self.cx.ty(e);
        proj(&ep, Proj::Deref(vt))
    }

    /// The number of entries in `view_writes` (for [`Self::view_write_at`]).
    pub(super) fn view_writes_mark(&self) -> usize {
        self.view_writes.as_ref().map_or(0, Vec::len)
    }
}
