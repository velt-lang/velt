//! The copies of a kept check's context that reloads check their edits in (`crate::kept`): made
//! before anybody waits for one, and dropped after, with what is found of the kept check between two saves
//! ([`KeptCheck::prepare`](crate::KeptCheck::prepare)). And the copies of the modules it was given.

use std::cell::RefCell;

use crate::ctx::Ctx;
use crate::kept_answers::{Finding, Took};
use crate::kept_literals::GpuCode;
use crate::SourceModule;
use velt_common::give_up::Pause;

type Slot = RefCell<Option<Box<Ctx<'static>>>>;

/// Declared before what the context borrows, so that it is dropped first.
#[derive(Default)]
pub(crate) struct Copies {
    /// The answers of the passes over the kept context, once they were looked for.
    pub(crate) answers: Finding,
    /// The next reload's.
    ready: Slot,
    /// One of the kept check at its end, for an edit that stays within its functions (`crate::kept_within`).
    ready_end: Slot,
    /// The last reload's, dropped with the next [`Self::prepare`]: that takes as long as a small
    /// edit's check. (Dropping it reads nothing it borrows, `crate::kept`.)
    used: Slot,
}

impl Copies {
    /// Makes the next reload's copy of `kept`, unless there is one.
    pub(crate) fn prepare(&self, kept: &Ctx<'static>) {
        self.used.take();
        let mut ready = self.ready.borrow_mut();
        if ready.is_none() {
            *ready = Some(Box::new(kept.clone()));
        }
    }

    /// Makes the next reload's copy of the kept check's end, once there is one.
    fn prepare_end(&self) {
        let Some(rules) = self.answers.found() else {
            return;
        };
        let mut ready = self.ready_end.borrow_mut();
        if let (None, Some(ended)) = (&*ready, rules.ended()) {
            *ready = Some(Box::new(ended.copy()));
        }
    }

    /// The copy of `ended` made ahead, or one made now.
    pub(crate) fn take_end(&self, ended: &crate::kept_within::Ended) -> Ctx<'static> {
        let ready = self.ready_end.take();
        ready.map_or_else(|| ended.copy(), |copy| *copy)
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
        self.used.replace(Some(Box::new(cx)));
    }
}

/// How many definitions a context has for its copy to have them written out: the memory a small program's
/// take isn't worth the time. A debug compiler does it for every program, for the tests, and so does one
/// with `VELT_KEPT_WRITTEN` set.
const MANY: usize = 8000;

/// The copy of `cx` a kept check is made of. A large program's definitions are written out in it: they take
/// 50 MB, and a reload reads a few hundred of them.
pub(crate) fn to_keep<'m>(cx: &mut Ctx<'m>) -> Ctx<'m> {
    let always = cfg!(debug_assertions) || std::env::var_os("VELT_KEPT_WRITTEN").is_some();
    if !always && cx.defs.iter_read().count() < MANY {
        return cx.clone();
    }
    let defs = std::mem::take(&mut cx.defs);
    let mut copy = cx.clone();
    copy.defs = defs.written_out();
    cx.defs = defs;
    copy
}

/// Makes the copies of the kept context `cx` share what is large in it: each takes only the
/// definitions written in it.
pub(crate) fn share(cx: &mut Ctx) {
    // (Written out when the context was kept, [`to_keep`].)
    if !cx.defs.is_shared() {
        cx.defs.share();
    }
    cx.info.share();
    cx.std_stubs.share();
    cx.std_walks.share();
    if let Some(records) = &mut cx.body_records {
        records.share();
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

impl crate::KeptCheck {
    /// Makes the copy of the kept context that the next reload checks its edit in, unless there
    /// is one. It takes longer than the check of a small edit, so the dev host makes it once it
    /// has answered a reload, when nobody waits for it.
    /// Then what the passes over the kept context answer, once (`crate::kept_answers`): that stands still
    /// when a save comes meanwhile and sets `waiting`, as the save waits for this, and goes on where it
    /// was the next time.
    /// Then the definitions these read back go again (`DefTable::put_away`).
    pub fn prepare(&self, waiting: &crate::Waiting) {
        self.prepare_standing_at(waiting, Pause::default());
    }

    /// [`Self::prepare`], where the finding of the answers, if it begins now, stands still at `pause`.
    pub fn prepare_standing_at(&self, waiting: &crate::Waiting, pause: Pause) {
        if let Some(before) = self.owned.before() {
            self.copies.prepare(before);
            let begun = (before, &self.owned.assumed);
            self.copies.answers.go_on(begun, waiting, pause);
            self.copies.prepare_end();
            self.gpu.get_or_init(|| GpuCode::of(before));
            if self.has_answers().is_some() {
                // SAFETY: the copies are of this kept check, which one thread uses at a time, and
                // nothing runs in one between two reloads; what is kept of the passes above, which read
                // every definition back, holds no reference to one.
                unsafe { before.defs.put_away() };
                if let Some(rules) = self.copies.answers.found() {
                    // SAFETY: as above.
                    rules.block().iter().for_each(|b| unsafe { b.put_away() });
                }
            }
        }
    }

    /// Ends the finding of the answers where it stands still, for the memory it holds: the program is
    /// checked cold now, and that gives another kept check. If it doesn't, for an error in the program,
    /// the next [`Self::prepare`] begins anew.
    pub fn stop_finding(&self) {
        self.copies.answers.stop();
    }

    /// Were the answers of the passes found ([`Self::prepare`]), for the next reload to go by, and how
    /// long did that take?
    pub fn has_answers(&self) -> Option<Took> {
        self.copies.answers.took()
    }

    /// Is the next reload's copy made ([`Self::prepare`])?
    pub fn is_prepared(&self) -> bool {
        self.copies.is_ready()
    }
}
