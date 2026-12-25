//! What std's unit keeps of the code of each of its definitions ([`Ctx::std_code`]) for the passes
//! of a check that go over the code a program has: each finds there what reading the body would
//! give, and decodes none.
//!
//! What is kept is written by the code of the pass that asks for it, run as std's stage ends.
//! With `VELT_UNITS_KEPT_CHECK=1` a check reads the bodies as well and compares: a pass that
//! starts to look at something else can't go on with what an older question kept.

use std::borrow::Cow;

use crate::body::lazy_std::Walk;
use crate::ctx::{Ctx, DefTable};
use crate::hir::{DefId, TyId};

#[derive(Clone, Default)]
pub(crate) struct StdCode {
    /// What the live walk finds (`lazy_std::live::kept`), where it is the same in every program.
    pub(crate) walk: Option<Walk>,
    /// The functions it names as values (`generic_fns::mark_shared_values`).
    pub(crate) refs: Option<Vec<DefId>>,
    /// The types of what it puts in `shared(...)` (`local_async::record`).
    pub(crate) shares: Option<Vec<TyId>>,
    /// What it replaces and runs (`exclusive::stores`).
    pub(crate) stores: Option<crate::ownership::BodyStores>,
    /// The types it writes of what it only borrows (`exclusive::runs_code`).
    pub(crate) borrowed: Option<Vec<TyId>>,
    /// What it writes when it is called as a value (`exclusive::runs_code`).
    pub(crate) value_writes: Option<crate::ownership::ValueWrites>,
    /// Where its params go (`value_params`).
    pub(crate) passes: Option<crate::value_params::Passes>,
}

/// What is kept of the definitions of `cx`, std's unit as its stage ends.
pub(super) fn keep(cx: &mut Ctx) -> DefTable<StdCode> {
    let walks = crate::body::lazy_std::std_walks(cx);
    (walks.into_iter().enumerate())
        .map(|(i, walk)| {
            let d = DefId(i as u32);
            StdCode {
                walk,
                refs: crate::generic_fns::refs(cx, d),
                shares: crate::ownership::shares(cx, d),
                stores: crate::ownership::body_stores(cx, d),
                borrowed: crate::ownership::borrowed_written(cx, d),
                value_writes: crate::ownership::value_writes(cx, d),
                passes: crate::ownership::passes(cx, d),
            }
        })
        .collect::<Vec<_>>()
        .into()
}

impl Ctx<'_> {
    /// What std's unit keeps of `d`'s code, when `d`'s code and record are still the unit's.
    pub(crate) fn kept_code(&self, d: DefId) -> Option<&StdCode> {
        let i = d.0 as usize;
        let kept = i < self.std_code.len() && self.defs.is_frozen(i) && self.info.is_frozen(i);
        kept.then(|| &self.std_code[i])
    }

    /// What `read` finds in the code of `d`: what std's unit keeps of it as `kept`, or what
    /// reading it gives. `None`: nothing.
    pub(crate) fn code_answer<T: Clone + PartialEq + std::fmt::Debug>(
        &self,
        d: DefId,
        kept: fn(&StdCode) -> &Option<T>,
        read: impl FnOnce(&Self) -> Option<T>,
    ) -> Option<Cow<'_, T>> {
        let Some(code) = self.kept_code(d) else {
            return read(self).map(Cow::Owned);
        };
        let kept = kept(code);
        if crate::body::lazy_std::kept_check() {
            assert_eq!(
                *kept,
                read(self),
                "ICE: what is kept of the code of std's definition {} is not what it has",
                d.0
            );
        }
        kept.as_ref().map(Cow::Borrowed)
    }
}

super::codec::sparse::sparse! {
    StdCode { walk, refs, shares, stores, borrowed, value_writes, passes }
}
