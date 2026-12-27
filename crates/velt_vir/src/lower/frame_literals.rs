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
        if !matches!(a.kind, E::AdtLit { .. }) {
            return false;
        }
        // (One the function owns it releases itself, once: the count then ends at 1.)
        if mode == PassMode::Copy || self.cx.jit {
            return false;
        }
        let ty = self.sub(a.ty);
        self.frame_boxed(ty) && !self.cx.keeps_param(def, i as u32)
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
        let boxed = self.cx.new_agg("frame box".into(), &[Ty::U64, Ty::Agg(a)]);
        let at = Place::local(self.temp(Ty::Agg(boxed)));
        let slot = match self.cx.tracked_class(ty) {
            true => TRACKED_COUNT + 1,
            false => 0,
        };
        let count = Rvalue::Use(cint(slot + 2, Ty::U64));
        self.assign(proj(&at, Proj::Field(0)), count);
        let object = proj(&at, Proj::Field(1));
        fill(self, &object);
        let p = self.addr(object);
        let p = Place::local(self.copy_to_temp(p, Ty::Ptr));
        if self.cx.tracked(ty) {
            self.innermost()
                .drops
                .push(DropEntry::Framed(p.clone(), ty));
        }
        Operand::Copy(p)
    }

    /// The object at `p` in this frame is gone: its fields are dropped.
    pub(super) fn drop_framed(&mut self, p: &Place, ty: TyId) {
        self.drop_fields_except(p.clone(), ty, &[]);
    }
}
