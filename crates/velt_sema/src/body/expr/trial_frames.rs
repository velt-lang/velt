//! The function's state a trial check changes (`FnCx::trial_with`), saved and restored.

use velt_common::Span;

use crate::body::{FnCx, Frame};

/// What [`FnCx::trial_frames`] saves.
pub(crate) struct TrialFrames {
    f: Frame,
    outer: Vec<Frame>,
    refused_reads: Vec<(Span, crate::body::closure_assigned::Refused)>,
    literal: crate::body::literal_locals::LiteralLocals,
    any_uses: crate::body::any_fallback::AnyUses,
    std_callback: Option<Vec<bool>>,
    void_task: Option<Span>,
}

impl FnCx<'_, '_> {
    /// The function's state a trial check changes, to restore after rolling it back (`Mark`
    /// restores the context): locals, captures, throws, moves, literal-local uses and the
    /// pending callback notes of the call being checked.
    pub(crate) fn trial_frames(&self) -> TrialFrames {
        crate::check_work::add_trial_locals(self.f.locals.len() as u64);
        TrialFrames {
            f: self.f.clone(),
            outer: self.outer.clone(),
            refused_reads: self.refused_reads.clone(),
            literal: self.literal.clone(),
            any_uses: self.any_uses.clone(),
            std_callback: self.std_callback.clone(),
            void_task: self.void_task,
        }
    }

    pub(crate) fn restore_trial_frames(&mut self, t: TrialFrames) {
        self.f = t.f;
        self.outer = t.outer;
        self.refused_reads = t.refused_reads;
        self.literal = t.literal;
        self.any_uses = t.any_uses;
        self.std_callback = t.std_callback;
        self.void_task = t.void_task;
    }
}
