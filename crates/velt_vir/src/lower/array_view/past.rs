//! What an array of a view type needs where it is a view, one call each (`Glue::View`): code that reads or
//! writes such an array asks by its header's length, which is 0 for a view and for an empty array,
//! and calls these there. They are rare and stay out of line, so the code that uses a plain array is as
//! small as in a program without views, and is inlined as there.
//!
//! What a view's code throws (a conversion, a proxy's trap) goes on from the caller where that has a way
//! for it: such a call gives the error back beside its result ([`FnLower::view_part_error`]), and the
//! caller asks for it after the call, on the rare way alone.

use velt_sema::hir::TyId;

use super::super::glue::Glue;
use super::super::hook_calls::{self as hooks, ty, HookTy};
use super::super::operand::proj;
use super::super::srcloc::ARG_LOC;
use super::super::{cint, unit, FnLower, ScopeKind, Work};
use super::{ViewFlush, ViewSync};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// One of them: its arguments are the header's address, and last the caller's place for its errors. What
/// it gives goes where the argument before that points, so that the callers' registers can be left as
/// they are (`vir::Function::keeps_registers`): a loop over plain arrays has a twin that calls these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ViewPart {
    /// `(header, index: u64, out: *ptr, at)`: the element past the header's length, or the range error;
    /// `.0`: is the index signed?
    Elem(bool),
    /// `(header, out: *ptr, at)`: the header to operate on: itself, or a view's mirror with every element.
    Whole,
    /// `(header, out: *u64, at)`: the length.
    Len,
    /// `(header, at)`: a view's mirror written back whole.
    Flush,
}

impl ViewPart {
    pub(in crate::lower) fn name(self, throws: bool) -> &'static str {
        match (self, throws) {
            (ViewPart::Elem(false), false) => "viewelem",
            (ViewPart::Elem(true), false) => "viewelemsigned",
            (ViewPart::Whole, false) => "viewwhole",
            (ViewPart::Len, false) => "viewlen",
            (ViewPart::Flush, false) => "viewflush",
            (ViewPart::Elem(false), true) => "viewelemthrows",
            (ViewPart::Elem(true), true) => "viewelemsignedthrows",
            (ViewPart::Whole, true) => "viewwholethrows",
            (ViewPart::Len, true) => "viewlenthrows",
            (ViewPart::Flush, true) => "viewflushthrows",
        }
    }

    /// `throws`: the error thrown, and whether there is one (a `u8`), go where the two arguments before
    /// the last point.
    pub(in crate::lower) fn sig(self, throws: bool) -> (Vec<Ty>, Ty) {
        let mut params = match self {
            ViewPart::Elem(_) => vec![Ty::Ptr, Ty::U64, Ty::Ptr, Ty::Ptr],
            ViewPart::Whole | ViewPart::Len => vec![Ty::Ptr, Ty::Ptr, Ty::Ptr],
            ViewPart::Flush => vec![Ty::Ptr, Ty::Ptr],
        };
        if throws {
            params.extend([Ty::Ptr, Ty::Ptr]);
        }
        (params, Ty::Unit)
    }

    /// The type of what it gives.
    fn gives(self) -> Option<Ty> {
        match self {
            ViewPart::Elem(_) | ViewPart::Whole => Some(Ty::Ptr),
            ViewPart::Len => Some(Ty::U64),
            ViewPart::Flush => None,
        }
    }
}

impl FnLower<'_, '_> {
    /// May the code a view of elements `e` runs in `part` (a proxy's trap, a getter, a conversion) throw an
    /// error that goes on from here, to a `catch` or out of this function?
    pub(super) fn view_part_throws(&mut self, part: ViewPart, e: TyId) -> bool {
        (self.leaves_to().is_some() || self.in_try()) && self.view_part_error(part, e).is_some()
    }

    /// The type of what the code a view of elements `e` runs in `part` throws.
    fn view_part_error(&mut self, part: ViewPart, e: TyId) -> Option<TyId> {
        // (Asked of the hooks alone: these arguments go nowhere.)
        let view = ty::ArrayView::arg(cint(0, Ty::Ptr));
        match part {
            ViewPart::Elem(_) => {
                let i = ty::USize::arg(cint(0, Ty::U64));
                hooks::array_view_sync_at(self, [e], view, i).error(self)
            }
            ViewPart::Whole => hooks::array_view_sync(self, [e], view).error(self),
            ViewPart::Len => hooks::array_view_len(self, [e], view).error(self),
            ViewPart::Flush => hooks::array_view_flush(self, [e], view).error(self),
        }
    }

    /// The call of `part` for an array of type `t`, given `args` (its header first), its result into `to`.
    pub(in crate::lower) fn view_call(
        &mut self,
        part: ViewPart,
        mut args: Vec<Operand>,
        t: TyId,
        to: Option<Place>,
    ) {
        // Of the rare way alone: what it gives is read out of it right after the call.
        let out = part.gives().map(|ty| Place::local(self.temp(ty)));
        args.extend(out.iter().map(|out| self.addr(out.clone())));
        let e = self.elem_ty(t);
        let throws = match self.view_part_throws(part, e) {
            true => self.view_part_error(part, e),
            false => None,
        };
        let thrown = throws.map(|throws| {
            let vt = self.cx.ty(throws);
            let (error, threw) = (Place::local(self.temp(vt)), Place::local(self.temp(Ty::U8)));
            self.assign(threw.clone(), Rvalue::Use(cint(0, Ty::U8)));
            args.extend([self.addr(error.clone()), self.addr(threw.clone())]);
            (throws, error, threw)
        });
        args.push(self.panic_at());
        // In the mode of the code that calls it: under a read lock counts have rules of their own.
        let work = Work::Glue(Glue::View(part, throws.is_some()), t);
        let f = self.cx.func_direct(work, self.mode);
        self.call(vir::Callee::Func(f), args, None, false);
        if let Some((throws, error, threw)) = thrown {
            let some = Rvalue::Binary(BinOp::Ne, Operand::Copy(threw), cint(0, Ty::U8));
            let some = self.rvalue_temp(Ty::Bool, some);
            let (left, on) = (self.new_block(), self.new_block());
            self.branch(some, left, on);
            self.switch_to(left);
            self.fill_throw_loc();
            self.route_error(Operand::Copy(error), throws);
            if !self.dead() {
                self.terminate(Terminator::Unreachable);
            }
            self.switch_to(on);
        }
        if let (Some(to), Some(out)) = (to, out) {
            self.assign(to, Rvalue::Use(Operand::Copy(out)));
        }
    }

    /// `Glue::View(part, throws)` of the array type `t`.
    pub(in crate::lower) fn view_glue(
        &mut self,
        (part, throws): (ViewPart, bool),
        args: &[vir::Local],
        t: TyId,
    ) {
        self.caller_loc = Some(ARG_LOC);
        self.caller_arg = args.last().copied();
        self.in_view_glue = true;
        let e = self.elem_ty(t);
        let error = match throws {
            true => self.view_part_error(part, e),
            false => None,
        };
        let caught = error.map(|ty| {
            let vt = self.cx.ty(ty);
            let slot = self.new_local(vt, Some("threw".into()));
            let handler = self.new_block();
            self.push_scope(ScopeKind::Try { handler, slot, ty });
            self.push_scope(ScopeKind::Block);
            (vt, slot, handler)
        });
        let mut catching = caught.is_some();
        let payload = self.cx.payload_ty(t);
        let bx = Place::local(args[0]);
        let hdr = proj(&bx, Proj::Deref(payload));
        let r = match part {
            ViewPart::Elem(signed) => {
                let i = Operand::Copy(Place::local(args[1]));
                let m = self.view_inline(hdr, t, ViewSync::Slots(vec![i.clone()]));
                // (The range error is no error of the view's code: it goes on by itself, as where the
                // element of a plain array is read.)
                self.uncaught_from_here(&mut catching);
                let (i, ity) = match signed {
                    true => (self.cast_to(i, Ty::U64, Ty::I64), Ty::I64),
                    false => (i, Ty::U64),
                };
                let p = self.elem_place_checked(&m, t, i, ity);
                self.addr(p)
            }
            ViewPart::Whole => {
                let m = self.view_inline(hdr, t, ViewSync::All);
                self.addr(m)
            }
            ViewPart::Len => self.view_len_of(hdr, t),
            ViewPart::Flush => {
                self.view_flush(Operand::Copy(bx), t, ViewFlush::All);
                unit()
            }
        };
        if let Some(ty) = part.gives() {
            let out = Place::local(args[args.len() - if throws { 4 } else { 2 }]);
            self.assign(proj(&out, Proj::Deref(ty)), Rvalue::Use(r));
        }
        self.uncaught_from_here(&mut catching);
        self.terminate(Terminator::Return(unit()));
        if let Some((vt, slot, handler)) = caught {
            self.switch_to(handler);
            let to = |k: usize, ty| proj(&Place::local(args[args.len() - k]), Proj::Deref(ty));
            self.assign(to(3, vt), Rvalue::Use(Operand::Copy(Place::local(slot))));
            self.assign(to(2, Ty::U8), Rvalue::Use(cint(1, Ty::U8)));
            self.terminate(Terminator::Return(unit()));
        }
    }

    /// Ends the scopes in which [`Self::view_glue`] takes the errors of the view's code, where they are open.
    fn uncaught_from_here(&mut self, catching: &mut bool) {
        if std::mem::take(catching) {
            self.pop_scope();
            self.scopes.pop();
        }
    }
}
