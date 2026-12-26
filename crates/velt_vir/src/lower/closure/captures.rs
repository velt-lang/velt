//! What a closure captured: which of it is moved, copied or shared, and where it is.

use velt_sema::hir::{DefId, PassMode, TyId};

use crate::lower::FnLower;
use crate::vir::{Operand, Ty};

impl FnLower<'_, '_> {
    /// The captures closure `def` takes by move (not shared), with their env field index and
    /// concrete type: what a `with` callback took along into the lock.
    pub(in crate::lower) fn moved_captures(&mut self, def: DefId) -> Vec<(u32, TyId)> {
        let f = self.cx.fn_def(def);
        let header = self.cx.env_header(def);
        let mut out = vec![];
        for (k, c) in f.captures.iter().enumerate() {
            let cell = f.body.locals[c.inner.0 as usize].boxed;
            let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
            if c.mode == PassMode::Owned && !c.share && !cell && self.cx.ty(ty) != Ty::Unit {
                out.push((header + k as u32, ty));
            }
        }
        out
    }

    /// The value `v` of type `ty`, captured as a copy (`PassMode::Copy`): another reference to a
    /// counted tuple in it (boxing/tuples.rs), which what keeps it owns.
    pub(in crate::lower) fn capture_copy(&mut self, v: Operand, ty: TyId) -> Operand {
        self.cx.note_tuple_copy(ty);
        match self.cx.needs_drop(ty) {
            true => self.share_value(v, ty),
            false => v,
        }
    }

    /// [`frame_captures`](Self::frame_captures) in a heap env, where a copy that holds a share
    /// (`capture_copy`) is owned.
    pub(in crate::lower) fn value_captures(&mut self, def: DefId) -> Vec<(u32, PassMode, TyId)> {
        let mut out = self.frame_captures(def);
        for (_, mode, ty) in &mut out {
            if self.cx.needs_drop(*ty) {
                *mode = PassMode::Owned;
            }
        }
        out
    }

    /// Value captures of closure `def` with their env field index and concrete type (shared
    /// cells are `cell_captures`, `weak` variables `weak_env_captures`), as an env in the frame
    /// of the function that made it holds them.
    pub(in crate::lower) fn frame_captures(&mut self, def: DefId) -> Vec<(u32, PassMode, TyId)> {
        let f = self.cx.fn_def(def);
        let header = self.cx.env_header(def);
        let mut out = vec![];
        for (k, c) in f.captures.iter().enumerate() {
            if f.body.locals[c.inner.0 as usize].weak {
                continue;
            }
            let cell = f.body.locals[c.inner.0 as usize].boxed;
            let ty = self.sub(f.body.locals[c.inner.0 as usize].ty);
            if matches!(c.mode, PassMode::Copy | PassMode::Owned)
                && !cell
                && self.cx.ty(ty) != Ty::Unit
            {
                out.push((header + k as u32, c.mode, ty));
            }
        }
        out
    }
}
