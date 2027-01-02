//! The async context in a state machine (velt/async_context, lower/async_context.rs). In a
//! program that enters a context (`Cx::context_frame_ty`), the state of every async function
//! (not a generator's: a generator runs in its caller's context) holds the frame current where
//! the state was made, another reference to it, which `init_state` stores. Its poll makes that
//! frame current at entry and gives the word it replaced back before each return and at the end
//! of an unwind, so the frame of a promise is the one current at its call at every resumption,
//! however it interleaves with other promises on the thread. The machine releases its frame where
//! it ends: done, threw, cancelled (before or after its start), or unwound. A spawned state starts
//! from the empty context.

use velt_sema::hir::TyId;

use crate::lower::{BlockId, FnLower};
use crate::vir::{Local, Operand, Place, Rvalue, Terminator, Ty};

/// The context of a poll function.
#[derive(Clone, Copy)]
pub(in crate::lower) struct PollCtx {
    /// The input holding the state's frame (`Frame | null`, spilled into the state).
    pub(super) frame: Local,
    ty: TyId,
    /// The word the frame replaced at entry.
    prev: Local,
    /// While the frame's release is lowered: a pad of a call in it has nothing else to drop.
    releasing: bool,
}

impl FnLower<'_, '_> {
    /// The frame input of the poll function being lowered, in a program that enters a context.
    /// A body without an `await` (`awaits`) gets none: it never suspends, so it runs whole in its
    /// first poll, which comes where the state is made (a call starts its promise at once, an
    /// embedded `await` polls it there, `Promise.all` polls its members in place), in the
    /// context current there.
    pub(super) fn declare_context(&mut self, awaits: bool) {
        if self.in_generator() || !awaits {
            return;
        }
        let Some(ty) = self.cx.context_frame_ty() else {
            return;
        };
        let vt = self.cx.ty(ty);
        let frame = self.new_local(vt, Some("context".into()));
        let prev = self.new_local(Ty::U64, Some("context_prev".into()));
        self.actx().ctx = Some(PollCtx {
            frame,
            ty,
            prev,
            releasing: false,
        });
    }

    /// A body found without an `await` that suspends all the same would poll in another context.
    pub(super) fn context_check_suspends(&mut self, awaits: bool) {
        let suspended = self.actx().next_tag > 1;
        if !awaits && suspended && !self.in_generator() && self.cx.context_frame_ty().is_some() {
            crate::lower::ice("an async function without an `await` suspends");
        }
    }

    fn poll_ctx(&self) -> Option<PollCtx> {
        self.asyncx.as_ref().and_then(|a| a.ctx)
    }

    /// At the start of a dispatch case: the state's frame becomes current.
    pub(super) fn context_enter_poll(&mut self) {
        let Some(c) = self.poll_ctx() else {
            return;
        };
        let w = self.rvalue_temp(
            Ty::U64,
            Rvalue::Cast(Operand::Copy(Place::local(c.frame)), Ty::U64),
        );
        let prev = self.context_swap(w);
        self.assign(Place::local(c.prev), Rvalue::Use(prev));
    }

    /// A block entering the state's context, then going on to `b` (a dispatch case's target),
    /// or `b` itself in a poll without a context. The entry block stays the dispatch switch,
    /// which spill.rs reads.
    pub(super) fn context_entry(&mut self, b: BlockId) -> BlockId {
        if self.poll_ctx().is_none() {
            return b;
        }
        let e = self.new_block();
        self.live[e.0 as usize] = true;
        self.switch_to(e);
        self.context_enter_poll();
        self.goto(b);
        e
    }

    /// The word the poll replaced at entry, current again.
    fn context_leave_poll(&mut self, c: PollCtx) {
        self.context_set(Operand::Copy(Place::local(c.prev)));
    }

    /// Every return of the finished poll function gives the replaced word back first.
    pub(super) fn context_restores(&mut self) {
        let Some(c) = self.poll_ctx() else {
            return;
        };
        for b in 0..self.blocks.len() {
            if !self.live[b] || !matches!(self.blocks[b].1, Some(Terminator::Return(_))) {
                continue;
            }
            let Some(Terminator::Return(r)) = self.blocks[b].1.take() else {
                continue;
            };
            // The block's statements go after the call, next to the return: a suspension is a
            // tag store right before a return (spill.rs `suspending_blocks`). They don't read
            // the word.
            let stmts = std::mem::take(&mut self.blocks[b].0);
            let locs = std::mem::take(&mut self.block_locs[b].0);
            let (at, outer) = (self.block_locs[b].1, self.loc);
            self.switch_to(BlockId(b as u32));
            self.context_leave_poll(c);
            let end = self.cur.0 as usize;
            self.blocks[end].0.extend(stmts);
            self.block_locs[end].0.extend(locs);
            self.loc = at;
            self.terminate(Terminator::Return(r));
            self.loc = outer;
        }
    }

    /// Where the machine ends (done, threw, cancelled): its frame is released. What the scopes
    /// own is dropped by then, though they are still open: the block may end several exits, each
    /// from a place that owned something else (error_exits.rs `end_link`). So the pad of a call in
    /// the release only ends the machine.
    pub(super) fn context_release(&mut self) {
        let Some(c) = self.poll_ctx() else {
            return;
        };
        let kept = self.pad_kept(0);
        // A cancel inside a drop or an awaited dispose has dropped those as well.
        let outside = self.pads.take_outside();
        for s in &mut self.scopes {
            s.pad_keep = 0;
        }
        self.actx().ctx = Some(PollCtx {
            releasing: true,
            ..c
        });
        self.drop_glue(Place::local(c.frame), c.ty);
        self.actx().ctx = Some(c);
        self.pads.put_outside(outside);
        self.restore_pad_kept(0, kept);
    }

    /// Is the frame's release being lowered?
    pub(in crate::lower) fn context_releasing(&self) -> bool {
        self.poll_ctx().is_some_and(|c| c.releasing)
    }

    /// The end of an unwind out of the poll: the frame released and the replaced word current.
    pub(in crate::lower) fn context_unwound(&mut self) {
        if let Some(c) = self.poll_ctx() {
            if !c.releasing {
                self.drop_glue(Place::local(c.frame), c.ty);
            }
            self.context_leave_poll(c);
        }
    }

    /// The value the frame field of a new state starts with: another reference to the current
    /// frame, or (`fresh`, a spawned state) the empty context.
    pub(in crate::lower) fn context_capture(&mut self, ty: TyId, fresh: bool) -> Operand {
        let vt = self.cx.ty(ty);
        if fresh {
            return self.rvalue_temp(vt, Rvalue::Cast(crate::lower::cint(0, Ty::U64), vt));
        }
        let w = self.context_get();
        let p = self.rvalue_temp(vt, Rvalue::Cast(w, vt));
        self.share_value(p, ty)
    }
}
