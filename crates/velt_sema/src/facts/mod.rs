//! What each body of a program says to the rest of it, as a record per function and closure ([`Said`]), for
//! a reload that asks what an edit changes for others (T-1233): where a body says what it said, every
//! answer about other bodies that goes by those facts stands.
//!
//! A fact is a number: what it is about in the highest bits ([`About`]), and below them a hash made of names
//! and structure ([`names`]), of no `DefId`, `TyId` or place. So one sees which fact came or went, and the
//! reason a check is run again is that fact in words.
//!
//! The record is the kept check's own ([`Record`], in `crate::kept_checks::Locks`): made from its bodies as the lock checks
//! find them, owned by its answers, and read by a save, never written. So it holds however a save ends
//! (one that is refused, called off or taken back), and a restart, which checks anew, makes it anew.

mod calls;
mod locks;
mod names;
mod record;
#[cfg(test)]
mod tests;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::DefId;

pub(crate) use calls::Calls;
pub(crate) use names::Known;
use names::Names;
pub(crate) use record::{Record, MIXED_UP};

/// What the facts are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum About {
    Lock,
    Made,
    Stored,
    View,
    Converted,
    Written,
    OfStd,
    Called,
    Typed,
    Captured,
    Fed,
    Keyed,
    Thrown,
}

/// Below what a fact is about.
const BITS: u32 = 59;

/// One thing a body says. Its number is good for comparing versions within one kept check, where two things
/// are told apart whatever they are called ([`names`]); 59 bits are too few for a disk, which is why it is
/// neither shown nor written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Fact(u64);

impl About {
    pub(crate) const ALL: [About; 13] = [
        About::Lock,
        About::Made,
        About::Stored,
        About::View,
        About::Converted,
        About::Written,
        About::OfStd,
        About::Called,
        About::Typed,
        About::Captured,
        About::Fed,
        About::Keyed,
        About::Thrown,
    ];

    /// The fact of which `hash` is made.
    pub(crate) fn fact(self, hash: u64) -> Fact {
        Fact((self as u64) << BITS | hash >> (64 - BITS))
    }

    /// What `fact` is about.
    fn of(fact: Fact) -> About {
        About::ALL[(fact.0 >> BITS) as usize]
    }

    pub(crate) fn words(self) -> &'static str {
        match self {
            About::Lock => "where it takes a lock",
            About::Made => "the functions it makes or gives to others",
            About::Stored => "the functions it stores in fields",
            About::View => "the types it converts an `any` to",
            About::Converted => "what it converts to `any` or another type",
            About::Written => "the object types whose fields it writes",
            About::OfStd => "the types it calls std's generic code with",
            About::Called => "the types it calls generic code with",
            About::Typed => "the types it uses",
            About::Captured => "what the functions it makes capture",
            About::Fed => "the fields it gives what isn't new",
            About::Keyed => "what it stores by key",
            About::Thrown => "what it throws or gives as a cause",
        }
    }
}

/// What one body says, each list in order and without a fact twice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    /// What the lock checks go by (`ownership::check_locked`, `module_state::check_locked_access`), beside
    /// what they find below a callback: as the modes and `ownership::check_exclusive` leave the body, which is
    /// where these checks begin.
    pub(crate) locks_after_modes: Box<[Fact]>,
}

impl Said {
    pub(crate) fn of(cx: &mut Ctx, d: DefId, known: &mut Known) -> Said {
        Said {
            locks_after_modes: locks::of(cx, d, known),
        }
    }
}

/// How many bodies say each fact.
#[derive(Default)]
pub(crate) struct Counted(FxHashMap<Fact, u32>);

impl Counted {
    pub(crate) fn of<'s>(all: impl Iterator<Item = &'s [Fact]>) -> Counted {
        let mut by = Counted::default();
        all.for_each(|facts| by.add(facts));
        by
    }

    /// One more body, which says `facts`.
    pub(crate) fn add(&mut self, facts: &[Fact]) {
        for fact in facts {
            *self.0.entry(*fact).or_default() += 1;
        }
    }

    /// How many facts there are.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// What the facts are about, among those `asked`, that the program says for the first time or no longer
    /// where `edited` are the bodies that said the first list and say the second now: the first of them, by
    /// the order of [`About`].
    pub(crate) fn news<'s>(
        &self,
        edited: impl Iterator<Item = (&'s [Fact], &'s [Fact])>,
        asked: impl Fn(About) -> bool,
    ) -> Option<About> {
        let mut more: FxHashMap<Fact, i64> = FxHashMap::default();
        for (was, is) in edited {
            was.iter().for_each(|f| *more.entry(*f).or_default() -= 1);
            is.iter().for_each(|f| *more.entry(*f).or_default() += 1);
        }
        let news = more.iter().filter(|(fact, more)| {
            let was = self.0.get(fact).map_or(0, |n| i64::from(*n));
            (was == 0) != (was + **more == 0)
        });
        news.map(|(fact, _)| About::of(*fact))
            .filter(|a| asked(*a))
            .min()
    }
}
