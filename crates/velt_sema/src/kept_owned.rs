//! What a kept check owns (`crate::kept`).

use std::any::Any;
use std::mem::ManuallyDrop;

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::generated::Slots;
use crate::kept::KeptCheck;
use crate::std_load::StdLoads;
use crate::SourceModule;

/// The heap address and length of a module slice: what a kept check checks the driver's
/// modules against.
pub(crate) type Place = (usize, usize);

pub(crate) fn place(modules: &[SourceModule]) -> Place {
    match modules.len() {
        // An empty slice's address means nothing: every empty one is the same place.
        0 => (0, 0),
        n => (modules.as_ptr() as usize, n),
    }
}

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

/// What of std a reload may load that the check it goes on from hasn't.
#[derive(Clone, Copy)]
pub struct Late<'a> {
    /// Loads the std modules asked for.
    pub run: &'a crate::LoadFn<'a>,
    /// The modules of the globals the edited code is the first to name (velt_loader
    /// `LoadState::globals_used`).
    pub globals: &'a [String],
}

/// What a reload loads the std modules with that its edit is the first to need: the driver's, which goes on
/// from the load of the kept check, and the kept check's own, which hold them from then on.
#[derive(Clone, Copy)]
pub(crate) struct Loader<'a> {
    pub(crate) late: Late<'a>,
    pub(crate) kept: &'a StdLoads,
}

impl Loader<'_> {
    /// Gives it to the reload's context `cx`, whose bodies then ask for a module as those of the first check
    /// did.
    ///
    /// # Safety
    ///
    /// `cx` must be dropped, or have its loads taken out, before what this borrows is.
    pub(crate) unsafe fn give(self, cx: &mut Ctx<'static>) {
        self.kept.begin_again();
        // SAFETY: the caller's promise; the batches are the kept check's, which outlives its copies.
        let (run, kept) = unsafe {
            (
                std::mem::transmute::<&crate::LoadFn<'_>, &'static crate::LoadFn<'static>>(
                    self.late.run,
                ),
                &*std::ptr::from_ref(self.kept),
            )
        };
        cx.loads = Some(crate::Loads {
            run,
            kept,
            serves: true,
            prebuilt: None,
            entries: None,
            entry_facts: None,
            known: None,
            same: None,
            std_before: &[],
        });
    }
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
