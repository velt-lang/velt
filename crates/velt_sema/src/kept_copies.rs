//! The copies of a kept check's context that reloads check their edits in (`crate::kept`): made
//! before anybody waits for one, and dropped after. And the copies of the modules it was given.

use std::cell::RefCell;

use crate::ctx::Ctx;
use crate::SourceModule;

type Slot = RefCell<Option<Box<Ctx<'static>>>>;

/// Declared before what the context borrows, so that it is dropped first.
#[derive(Default)]
pub(crate) struct Copies {
    /// The next reload's.
    ready: Slot,
    /// The last reload's, dropped with the next [`Self::prepare`]: that takes as long as a small
    /// edit's check. (Dropping it reads nothing it borrows, `crate::kept`.)
    used: RefCell<Vec<Box<Ctx<'static>>>>,
    /// The next one that checks its functions alone starts from (`crate::kept_unit::copy`).
    unit: RefCell<Option<Box<Unit>>>,
}

/// A copy of the kept check as a finished unit, and one of its finished program.
type Unit = (Ctx<'static>, crate::hir::Program);

impl Copies {
    /// Makes the next reload's copy of `kept`, unless there is one.
    pub(crate) fn prepare(&self, kept: &Ctx<'static>) {
        self.used.borrow_mut().clear();
        let mut ready = self.ready.borrow_mut();
        if ready.is_none() {
            *ready = Some(Box::new(kept.clone()));
        }
    }

    /// Makes with `make` what the next reload that checks its functions alone starts from, unless
    /// there is one.
    pub(crate) fn prepare_unit(&self, make: impl FnOnce() -> Unit) {
        let mut unit = self.unit.borrow_mut();
        unit.get_or_insert_with(|| Box::new(make()));
    }

    /// What [`Self::prepare_unit`] made, or `make` makes now.
    pub(crate) fn take_unit(&self, make: impl FnOnce() -> Unit) -> Unit {
        self.unit.take().map_or_else(make, |copy| *copy)
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready.borrow().is_some()
    }

    /// The copy of `kept` made ahead, or one made now.
    pub(crate) fn take(&self, kept: &Ctx<'static>) -> Ctx<'static> {
        let ready = self.ready.take();
        ready.map_or_else(|| kept.clone(), |copy| *copy)
    }

    /// `cx` is used: to drop when nobody waits.
    pub(crate) fn drop_later(&self, cx: Ctx<'static>) {
        self.used.borrow_mut().push(Box::new(cx));
    }
}

/// Bitwise copies of modules owned elsewhere, but for those at `fresh`, which are owned here:
/// only those are dropped.
pub(crate) struct Shallow {
    pub(crate) modules: Vec<SourceModule>,
    pub(crate) fresh: Vec<usize>,
}

impl Drop for Shallow {
    fn drop(&mut self) {
        for &i in &self.fresh {
            // SAFETY: an owned module, dropped once; the copies are left alone below.
            unsafe { std::ptr::drop_in_place(&mut self.modules[i]) }
        }
        // SAFETY: every element is either dropped above or a copy that must not be.
        unsafe { self.modules.set_len(0) }
    }
}
