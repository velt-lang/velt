//! An object literal given to a function that doesn't keep it (kept_params.rs), where its type is a
//! counted one: its box is made in the caller's frame, not on the heap (#7470). Which types are
//! counted is decided for the whole program; an options object (`light.set({ intensity: 2 })`) would
//! cost a block at every call because of code far from it.
//!
//! The box is the same, a count in front of the object: the function counts as it does with any
//! other. Its count starts at 2, so that no release in the call is the last one, and it has a slot's
//! number where the cycle collector tracks the type, so that a release doesn't have it join a tracked
//! set (rc_tracked.rs). A function that owns its parameter (`function f({ n = 1 }: Options)` moves it
//! into the variable it takes apart) releases it once more than it retains it, which leaves 1. At the end
//! of the statement the caller drops the object's fields.
//!
//! An array literal of numbers, or the rest arguments of a call (`String.fromCharCode(65)`), is made so
//! too, counted or not: its elements lie in the frame, under a header with capacity 0, which owns no
//! buffer to free (as a table's, tables.rs).
//!
//! Not in `velt dev`: the caller's code may go on after an edit, and call a version of the function
//! that keeps the object. In an async function or a generator the box moves to the function's state where
//! an `await` or a `yield` comes before the end of the statement, as every variable whose address is
//! kept does (async_fn/spill).

use velt_sema::hir::{self, DefId, ExprKind as E, PassMode, TyId};

use super::operand::proj;
use super::rc_tracked::TRACKED_COUNT;
use super::state::DropEntry;
use super::{cint, FnLower};
use crate::vir::{AggId, Operand, Place, Proj, Rvalue, Ty};

/// The largest object kept in a frame, in bytes.
const MOST: u32 = 512;

impl FnLower<'_, '_> {
    /// [`Self::frame_literal`] of argument `i` of the `n` given to `callee`, whose parameters before
    /// them, if any, are its receiver.
    pub(super) fn frames_arg(
        &mut self,
        a: &hir::Expr,
        mode: PassMode,
        callee: Option<DefId>,
        (i, n): (usize, usize),
    ) -> bool {
        callee.is_some_and(|d| {
            let first = self.cx.fn_def(d).params.len().saturating_sub(n);
            self.frame_literal(a, mode, d, first + i)
        })
    }

    /// Is the argument `a` for parameter `i` of `def`, passed as `mode`, a literal whose box the frame
    /// can hold?
    fn frame_literal(&mut self, a: &hir::Expr, mode: PassMode, def: DefId, i: usize) -> bool {
        // (To a parameter that may be left out, as one that is there.)
        let a = match &a.kind {
            E::WrapSome(x) => x,
            _ => a,
        };
        let array = match &a.kind {
            E::AdtLit { .. } => None,
            E::ArrayLit(es) if !es.is_empty() => Some(es.len()),
            _ => return false,
        };
        // (One the function owns it releases itself, once: the count then ends at 1.)
        if mode == PassMode::Copy || self.cx.jit {
            return false;
        }
        let ty = self.sub(a.ty);
        let fits = match array {
            // (A function that owns an array may give its buffer more room.)
            Some(n) => mode == PassMode::Borrow && self.frame_elems(ty, n),
            None => self.frame_boxed(ty),
        };
        fits && !self.cx.keeps_param(def, i as u32)
    }

    /// Can the frame hold the `n` elements of an array of type `ty`: numbers or booleans?
    fn frame_elems(&mut self, ty: TyId, n: usize) -> bool {
        if self.cx.boxed(ty) && (self.cx.lock_counted(ty) || self.cx.weak_capable(ty)) {
            return false;
        }
        let elem = self.elem_ty(ty);
        let Some(size) = self.cx.ty(elem).scalar_size() else {
            return false;
        };
        // A view is told by the low bit of its data pointer (array_view.rs), which bytes may have.
        let told = self.cx.array_view(ty) && size < 2;
        !told && !self.cx.needs_drop(elem) && n as u64 * u64::from(size) <= u64::from(MOST)
    }

    /// The array of type `ty` of the elements `vals`, in the frame.
    pub(super) fn frame_array(&mut self, ty: TyId, vals: Vec<Operand>) -> Operand {
        let elem = self.elem_ty(ty);
        let vt = self.cx.ty(elem);
        let n = cint(vals.len() as i128, Ty::U64);
        let elems = self
            .cx
            .new_agg("frame elements".into(), &vec![vt; vals.len()]);
        let data = Place::local(self.temp(Ty::Agg(elems)));
        for (i, v) in vals.into_iter().enumerate() {
            self.assign(proj(&data, Proj::Field(i as u32)), Rvalue::Use(v));
        }
        let data = self.addr(data);
        let a = self.cx.array_agg();
        let header = Rvalue::Aggregate(a, vec![data, n, cint(0, Ty::U64)]);
        if self.cx.boxed(ty) {
            return self.frame_block(a, 2, |lw, at| lw.assign(at.clone(), header));
        }
        let at = Place::local(self.temp(Ty::Agg(a)));
        self.assign(at.clone(), header);
        Operand::Copy(at)
    }

    fn frame_boxed(&mut self, ty: TyId) -> bool {
        if !self.cx.boxed(ty)
            || self.cx.is_class(ty)
            || self.cx.lock_counted(ty)
            || self.cx.freezable(ty)
            || self.cx.weak_capable(ty)
        {
            return false;
        }
        let payload = self.cx.payload_ty(ty);
        let (size, align) = self.cx.size_align(payload);
        size <= MOST && align <= 8
    }

    /// The box of a new object of type `ty` in the frame; `fill` writes the object `a` at the place it
    /// is given.
    pub(super) fn frame_box(
        &mut self,
        ty: TyId,
        a: AggId,
        fill: impl FnOnce(&mut Self, &Place),
    ) -> Operand {
        let slot = match self.cx.tracked_class(ty) {
            true => TRACKED_COUNT + 1,
            false => 0,
        };
        let p = self.frame_block(a, slot + 2, fill);
        if self.cx.tracked(ty) {
            let at = self.operand_place(p.clone(), Ty::Ptr);
            self.innermost().drops.push(DropEntry::Framed(at, ty));
        }
        p
    }

    /// The address of an `a` that `fill` writes, in the frame, with the count word `count` in front.
    fn frame_block(
        &mut self,
        a: AggId,
        count: i128,
        fill: impl FnOnce(&mut Self, &Place),
    ) -> Operand {
        let boxed = self.cx.new_agg("frame box".into(), &[Ty::U64, Ty::Agg(a)]);
        let at = Place::local(self.temp(Ty::Agg(boxed)));
        let count = Rvalue::Use(cint(count, Ty::U64));
        self.assign(proj(&at, Proj::Field(0)), count);
        let object = proj(&at, Proj::Field(1));
        fill(self, &object);
        let p = self.addr(object);
        Operand::Copy(Place::local(self.copy_to_temp(p, Ty::Ptr)))
    }

    /// The object at `p` in this frame is gone: its fields are dropped.
    pub(super) fn drop_framed(&mut self, p: &Place, ty: TyId) {
        self.drop_fields_except(p.clone(), ty, &[]);
    }
}
