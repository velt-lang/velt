//! Element access on a view type (array_view.rs): an index read or an assignment target,
//! with only the element it reaches brought up to date on a view. A view's own header has
//! length 0, so an index below the header's length is a plain array's element, reached as in
//! any array, and only past it is the view bit tested. So it is after a write into the element: a
//! plain array stays one, and has nothing to write back.

use velt_sema::hir::{self, TyId};

use super::array_view::{ViewFlush, ViewPart, ViewSync};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::FnLower;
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

    fn flush(self, at: Operand) -> ViewFlush {
        match self {
            Reach::Store(_) => ViewFlush::Stored(vec![at]),
            Reach::Read | Reach::Through(_) => ViewFlush::Slots(vec![at]),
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

impl FnLower<'_, '_> {
    /// What a view's mirror of `e`s holds for the elements no read asked for when `x` is stored over
    /// one, as an argument (`arrayViewSyncStore`): `x`, or an empty string for a string. A read
    /// compares what the mirror holds with the original's element, so any `e` will do, and with a use of
    /// the string here LLVM keeps it in memory where a plain array's store has it in registers.
    fn view_stand_in(&mut self, e: TyId, x: Operand) -> Operand {
        let vt = self.cx.ty(e);
        let text = !self.cx.is_ph(e) && matches!(self.cx.kind(e), hir::TyKind::Str);
        let at = match vt {
            _ if text => self.empty_text(vt),
            Ty::Agg(_) => Place::local(self.copy_to_temp(x, vt)),
            _ => return x,
        };
        self.addr(at)
    }

    /// A string of no characters in a temporary of its own.
    pub(super) fn empty_text(&mut self, vt: Ty) -> Place {
        let empty = Place::local(self.temp(vt));
        for k in 0..3 {
            let zero = Rvalue::Use(super::cint(0, Ty::U64));
            self.assign(proj(&empty, Proj::Field(k)), zero);
        }
        empty
    }

    /// [`ViewSync::Store`] of the view object `v` of elements `e`; `caught`: a `catch` of this
    /// function takes a `TypeError`.
    pub(super) fn view_store_sync(&mut self, v: Operand, e: TyId, i: Operand, caught: bool) {
        let stored = self
            .view_stored
            .take()
            .filter(|_| self.cx.ty(e) != Ty::Unit);
        let (view, i) = (ty::ArrayView::arg(v.clone()), ty::USize::arg(i));
        if let Some(x) = stored {
            // One call, which converts nothing, so nothing here can fail.
            let x = ty::Gen::arg(self.view_stand_in(e, x));
            _ = hooks::array_view_sync_store(self, [e], view, i, x).emit(self);
            return;
        }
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
        let at = Operand::Const(vir::Const::int(i128::from(index)), Ty::U64);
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
    /// barrier made one): only that element is written back, as `reach` says.
    pub(super) fn view_write_at(&mut self, reach: Reach, t: TyId, iu: Operand) {
        let Some(mark) = reach.mark() else {
            return;
        };
        if let Some(w) = &mut self.view_writes {
            if w.len() == mark + 1 && w[mark].1 == t {
                w[mark].2 = reach.flush(iu);
            }
        }
    }

    /// Of the write into the element that [`Self::view_write_at`] was told of: the local that says
    /// whether the access went past the header's length, without which there is nothing to write
    /// back.
    fn view_write_past(&mut self, reach: Reach, t: TyId) -> Option<vir::Local> {
        let mark = reach.mark()?;
        let w = self.view_writes.as_ref()?;
        if self.dead() || w.len() != mark + 1 || w[mark].1 != t {
            return None;
        }
        let past = self.temp(Ty::Bool);
        let at = &mut self.view_writes.as_mut()?[mark].2;
        let what = std::mem::replace(at, ViewFlush::All);
        *at = ViewFlush::Past(past, Box::new(what));
        Some(past)
    }

    fn went_past(&mut self, past: Option<vir::Local>, went: bool) {
        if let Some(past) = past {
            let went = Operand::Const(vir::Const::Bool(went), Ty::Bool);
            self.assign(Place::local(past), Rvalue::Use(went));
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
        self.view_write_at(reach, t, iu.clone());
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
        let p = match self.view_index_elem(arr, t, index, given.clone(), reach, None) {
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
    /// An index equal to the array's length (a view's: its original's) goes to `at_len`, when
    /// given (`assign_at_length`, #5902).
    pub(super) fn view_index_elem(
        &mut self,
        arr: &Place,
        t: TyId,
        index: &hir::Expr,
        given: Option<Operand>,
        reach: Reach,
        at_len: Option<vir::BlockId>,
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
        self.view_write_at(reach, t, iu.clone());
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let base = self.retained_hop(arr, t);
        let hdr = proj(&base, Proj::Deref(payload));
        // In a temporary, as a plain array's check has it: the passes that join range checks know it so.
        let len = Rvalue::Use(Operand::Copy(proj(&hdr, Proj::Field(1))));
        let len = self.rvalue_temp(Ty::U64, len);
        let inb = Rvalue::Binary(BinOp::Lt, iu.clone(), len.clone());
        let inb = self.rvalue_temp(Ty::Bool, inb);
        let ep = Place::local(self.temp(Ty::Ptr));
        let past = self.view_write_past(reach, t);
        let (fast, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.note_view_slow(&hdr, &inb);
        self.branch(inb.clone(), fast, slow);
        self.switch_to(fast);
        let p = self.elem_place(&hdr, iu.clone(), e);
        let a = self.addr(p);
        self.assign(ep.clone(), Rvalue::Use(a));
        self.went_past(past, false);
        self.goto(done);
        self.switch_to(slow);
        if self.view_elem_call(
            (&hdr, t),
            (&i, ity),
            (&inb, &len),
            at_len.is_some(),
            reach,
            &ep,
        ) {
            self.goto(done);
            self.switch_to(done);
            let vt = self.cx.ty(e);
            return Some(proj(&ep, Proj::Deref(vt)));
        }
        self.went_past(past, true);
        if reach.mark().is_some() {
            self.undefined_set_at(&hdr, t, i.clone(), ity);
        }
        let m = self.view_inline(hdr, t, reach.sync(iu.clone()));
        if let Some(at_len) = at_len {
            // The mirror now holds each element up to `i` the original has: only an index it
            // doesn't hold may be the length, which a view asks its original for.
            let len = Operand::Copy(proj(&m, Proj::Field(1)));
            let held = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, iu.clone(), len));
            self.view_check_next(&inb);
            self.note_view_check(&held);
            let (inside, out) = (self.new_block(), self.new_block());
            self.branch(held, inside, out);
            self.switch_to(inside);
            let p = self.elem_place(&m, iu.clone(), e);
            let a = self.addr(p);
            self.assign(ep.clone(), Rvalue::Use(a));
            self.goto(done);
            self.switch_to(out);
            // `arr` is retained above, where a hop is.
            let hops = std::mem::replace(&mut self.retain_hops, false);
            let n = self.view_len(arr, t);
            self.retain_hops = hops;
            let eq = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, iu, n));
            let past = self.new_block();
            self.branch(eq, at_len, past);
            self.switch_to(past);
        }
        let p = match reach.mark().is_none() && self.undefined_past_end(t) {
            true => self.elem_or_undefined(&m, t, i, ity),
            false => {
                self.view_check_next(&inb);
                self.elem_place_checked(&m, t, i, ity)
            }
        };
        let a = self.addr(p);
        self.assign(ep.clone(), Rvalue::Use(a));
        self.goto(done);
        self.switch_to(done);
        let vt = self.cx.ty(e);
        Some(proj(&ep, Proj::Deref(vt)))
    }

    /// The way on past the length of the header `hdr` of the array type `t`, for a read of element `i`: one
    /// call, whose result is the element's address ([`ViewPart::Elem`]), into `ep`. A loop's copy and a
    /// run's have the range error alone there where the array is plain (view_unswitch). `false`: written
    /// out, as a `catch` here takes the error, or the array may have other elements there.
    fn view_elem_call(
        &mut self,
        (hdr, t): (&Place, TyId),
        (i, ity): (&Operand, Ty),
        (inb, len): (&Operand, &Operand),
        at_len: bool,
        reach: Reach,
        ep: &Place,
    ) -> bool {
        let e = self.elem_ty(t);
        if at_len
            || reach.mark().is_some()
            || self.dead()
            || self.undefined_past_end(t)
            || self.cx.is_ph(e)
            || (self.user_body && self.cast_error_caught())
        {
            return false;
        }
        let slow = self.cur;
        let signed = ity.is_signed();
        let past = self.new_block();
        self.live[past.0 as usize] = true;
        self.switch_to(past);
        let shown = match signed {
            true => (i.clone(), ity),
            false => (self.cast_to(i.clone(), ity, Ty::U64), Ty::U64),
        };
        self.out_of_bounds(hdr, t, shown, len.clone(), false);
        // Only a copy goes there.
        self.live[past.0 as usize] = false;
        self.note_view_past(inb, past);
        self.switch_to(slow);
        let i = match signed {
            true => self.cast_to(i.clone(), ity, Ty::I64),
            false => i.clone(),
        };
        let from = if signed { Ty::I64 } else { ity };
        let i = self.cast_to(i, from, Ty::U64);
        let hdr = self.addr(hdr.clone());
        self.view_call(ViewPart::Elem(signed), vec![hdr, i], t, Some(ep.clone()));
        true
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
