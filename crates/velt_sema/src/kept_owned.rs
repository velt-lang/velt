//! What a kept check owns (`crate::kept`).

use std::any::Any;
use std::mem::ManuallyDrop;

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::generated::Slots;
use crate::kept::KeptCheck;
use crate::std_load::StdLoads;
use crate::SourceModule;

/// A kept check's clone and what it borrows, dropped in that order.
pub(crate) struct Owned {
    /// The context after its bodies were checked, before the passes that follow (`stash`), or, of a
    /// check that stashed none (`before_passes`), as it was at its end.
    pub(crate) ctx: ManuallyDrop<Box<Ctx<'static>>>,
    pub(crate) before_passes: bool,
    pub(crate) ends: Ends,
    /// Held for the modules the context borrows from it.
    pub(crate) stage: Option<Box<dyn Any>>,
    /// The modules a generator made during the check.
    pub(crate) made: Slots,
    pub(crate) input: Option<Vec<SourceModule>>,
    pub(crate) sources: Option<Vec<SourceModule>>,
    /// Boxed: the context has it (`ForReload::served`).
    pub(crate) loads: Option<Box<StdLoads>>,
    /// What the last round began with: a reload's check asks what is new to it.
    pub(crate) assumed: Assumed,
}

/// What is left of the context at the end of the check.
pub(crate) struct Ends {
    pub(crate) diags: velt_common::Diagnostics,
    /// `ForReload::rounds_warned`.
    pub(crate) rounds_warned: bool,
    /// The modules checked, those included that the passes after the bodies' check asked for.
    pub(crate) modules: Vec<&'static SourceModule>,
    pub(crate) definitions: usize,
}

impl Owned {
    /// The context a reload begins with.
    pub(crate) fn before(&self) -> Option<&Ctx<'static>> {
        self.before_passes.then(|| &**self.ctx)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: dropped once, here, before the fields it borrows (dropped after this).
        unsafe { ManuallyDrop::drop(&mut self.ctx) }
    }
}

impl KeptCheck {
    /// The modules checked, in the order of the context's.
    pub(crate) fn modules(&self) -> &[&'static SourceModule] {
        &self.owned.ends.modules
    }

    /// The number of the context's definitions when the check ended.
    pub fn definitions(&self) -> usize {
        self.owned.ends.definitions
    }
}
