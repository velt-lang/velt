//! What an array of a view type needs where it is a view, one call each (`Glue::View`): code that reads or
//! writes such an array asks by its header's length, which is 0 for a view and for an empty array,
//! and calls these there. They are rare and stay out of line, so the code that uses a plain array is as
//! small as in a program without views, and is inlined as there.

use velt_sema::hir::TyId;

use super::super::glue::Glue;
use super::super::operand::proj;
use super::super::srcloc::ARG_LOC;
use super::super::{unit, FnLower, Work};
use super::{ViewFlush, ViewSync};
use crate::vir::{self, Operand, Place, Proj, Terminator, Ty};

/// One of them: its arguments are the header's address, and last the caller's place for its errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ViewPart {
    /// `(header, index: u64, at) -> ptr`: the element past the header's length, or the range error;
    /// `.0`: is the index signed?
    Elem(bool),
    /// `(header, at) -> ptr`: the header to operate on: itself, or a view's mirror with every element.
    Whole,
    /// `(header, at) -> u64`: the length.
    Len,
    /// `(header, at)`: a view's mirror written back whole.
    Flush,
}

impl ViewPart {
    pub(in crate::lower) fn name(self) -> &'static str {
        match self {
            ViewPart::Elem(false) => "viewelem",
            ViewPart::Elem(true) => "viewelemsigned",
            ViewPart::Whole => "viewwhole",
            ViewPart::Len => "viewlen",
            ViewPart::Flush => "viewflush",
        }
    }

    pub(in crate::lower) fn sig(self) -> (Vec<Ty>, Ty) {
        match self {
            ViewPart::Elem(_) => (vec![Ty::Ptr, Ty::U64, Ty::Ptr], Ty::Ptr),
            ViewPart::Whole => (vec![Ty::Ptr, Ty::Ptr], Ty::Ptr),
            ViewPart::Len => (vec![Ty::Ptr, Ty::Ptr], Ty::U64),
            ViewPart::Flush => (vec![Ty::Ptr, Ty::Ptr], Ty::Unit),
        }
    }
}

impl FnLower<'_, '_> {
    /// The call of `part` for an array of type `t`, given `args` (its header first), its result into `to`.
    pub(in crate::lower) fn view_call(
        &mut self,
        part: ViewPart,
        mut args: Vec<Operand>,
        t: TyId,
        to: Option<Place>,
    ) {
        args.push(self.panic_at());
        // In the mode of the code that calls it: under a read lock counts have rules of their own.
        let work = Work::Glue(Glue::View(part), t);
        let f = self.cx.func_direct(work, self.mode);
        self.call(vir::Callee::Func(f), args, to, false);
    }

    /// `Glue::View(part)` of the array type `t`.
    pub(in crate::lower) fn view_glue(&mut self, part: ViewPart, args: &[vir::Local], t: TyId) {
        self.caller_loc = Some(ARG_LOC);
        self.caller_arg = args.last().copied();
        self.in_view_glue = true;
        let payload = self.cx.payload_ty(t);
        let bx = Place::local(args[0]);
        let hdr = proj(&bx, Proj::Deref(payload));
        let r = match part {
            ViewPart::Elem(signed) => {
                let i = Operand::Copy(Place::local(args[1]));
                let m = self.view_inline(hdr, t, ViewSync::Slots(vec![i.clone()]));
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
        self.terminate(Terminator::Return(r));
    }
}
