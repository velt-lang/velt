//! The copies of a kept check's context that reloads check their edits in (`crate::kept`): made
//! before anybody waits for one, and dropped after, with what is found of the kept check between two saves
//! ([`KeptCheck::prepare`](crate::KeptCheck::prepare)). And the copies of the modules it was given.

use std::cell::RefCell;
use std::rc::Rc;

use crate::ctx::Ctx;
use crate::kept_literals::GpuCode;
use crate::kept_rules::{Rules, Waiting};
use crate::SourceModule;
use velt_common::give_up::{until, Token};

type Slot = RefCell<Option<Box<Ctx<'static>>>>;

/// Declared before what the context borrows, so that it is dropped first.
#[derive(Default)]
pub(crate) struct Copies {
    /// The next reload's.
    ready: Slot,
    /// The last reload's, dropped with the next [`Self::prepare`]: that takes as long as a small
    /// edit's check. (Dropping it reads nothing it borrows, `crate::kept`.)
    used: Slot,
    /// The answers of the passes over the kept context ([`Self::rules`]), once they were looked for.
    rules: RefCell<Option<Option<Rc<Rules<'static>>>>>,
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

    /// Were the answers looked for ([`Self::find_rules`])?
    pub(crate) fn has_rules(&self) -> bool {
        self.rules.borrow().is_some()
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready.borrow().is_some()
    }

    /// The copy of `kept` made ahead, or one made now.
    pub(crate) fn take(&self, kept: &Ctx<'static>) -> Ctx<'static> {
        let ready = self.ready.take();
        ready.map_or_else(|| kept.clone(), |copy| *copy)
    }

    /// What the passes over `kept` answer, if that was looked for ([`Self::find_rules`]).
    pub(crate) fn rules(&self) -> Option<Rc<Rules<'static>>> {
        self.rules.borrow().clone().flatten()
    }

    /// Looks for the answers of the passes over `kept`, unless that is done: as long as a reload
    /// without them takes, so when nobody waits: they are left for the next time once somebody does
    /// (`waiting`), or once `token` says so. On sema's thread, for which this one does.
    pub(crate) fn find_rules(&self, kept: &Ctx<'static>, waiting: &Waiting, token: &Token) {
        struct Shared<'a>(&'a Copies, &'a Ctx<'static>, &'a Waiting);
        // SAFETY: both are used on sema's thread alone while this thread waits for it, so the `Rc`s
        // in them are never touched from two threads at once.
        unsafe impl Sync for Shared<'_> {}
        impl Shared<'_> {
            // A method, so that the closure captures the wrapper, not its fields.
            fn find(&self) {
                *self.0.rules.borrow_mut() = crate::kept_rules::of(self.1.clone(), self.2);
            }
        }
        if self.rules.borrow().is_none() {
            let shared = Shared(self, kept, waiting);
            // `None`: it left at a pass, and what it worked on was a copy.
            let _ = until(token, || {
                crate::generating::on_sema_thread(|_| shared.find())
            });
        }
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
    /// Then what the passes over the kept context answer, once (`crate::kept_rules`), unless a save
    /// comes meanwhile and sets `waiting`: it is asked before every pass, as a save waits for this.
    /// Then the definitions these read back go again (`DefTable::put_away`).
    pub fn prepare(&self, waiting: &crate::Waiting) {
        self.prepare_until(waiting, &Token::watching(waiting.clone()));
    }

    /// [`Self::prepare`], left where `token` says so.
    pub fn prepare_until(&self, waiting: &crate::Waiting, token: &Token) {
        if let Some(before) = self.owned.before() {
            self.copies.prepare(before);
            self.copies.find_rules(before, waiting, token);
            self.gpu.get_or_init(|| GpuCode::of(before));
            if self.copies.has_rules() {
                // SAFETY: the copies are of this kept check, which one thread uses at a time, and
                // nothing runs in one between two reloads; what is kept of the passes above, which read
                // every definition back, holds no reference to one.
                unsafe { before.defs.put_away() };
                if let Some(rules) = self.copies.rules() {
                    // SAFETY: as above.
                    rules.block().iter().for_each(|b| unsafe { b.put_away() });
                }
            }
        }
    }

    /// Were the answers of the passes found ([`Self::prepare`]), for the next reload to go by?
    pub fn has_answers(&self) -> bool {
        self.copies.has_rules()
    }

    /// Is the next reload's copy made ([`Self::prepare`])?
    pub fn is_prepared(&self) -> bool {
        self.copies.is_ready()
    }
}
