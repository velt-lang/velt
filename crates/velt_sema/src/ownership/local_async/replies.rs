//! What a walk asked about the type of the captured value ([`Question`]), and what the type replied.
//! That is all a walk knows of the type, so another type with the same replies to the same questions
//! gets the same answer (`super::settled`): a program whose components each capture an object of their
//! own class asks about its functions once, not once per class. Questions are numbered, and a set of
//! them is a set of bits.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::TyId;

use super::changes::Memo;

/// A question about the type of a captured value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Question {
    /// Can a value of this type be, or hold, the captured value or a part of it
    /// ([`super::held_types::can_hold`])?
    Holds(TyId),
    /// Is a callback's parameter of this type handed the captured value or a part of it, or a value
    /// that holds one ([`super::passed::handed`])?
    Hands(TyId),
    /// Is it handed the captured value or a part of it itself?
    HandsItself(TyId),
    /// Is the captured value a function ([`super::types::fn_like`])?
    IsFunction,
}

impl Question {
    fn reply(self, cx: &mut Ctx, root: TyId, memo: &Memo) -> bool {
        match self {
            Question::Holds(part) => super::held_types::holds(cx, part, root, memo),
            Question::Hands(param) => super::passed::hands(cx, root, param, memo).is_some(),
            Question::HandsItself(param) => {
                super::passed::hands(cx, root, param, memo) == Some(true)
            }
            Question::IsFunction => super::types::fn_like(cx, root),
        }
    }
}

/// A set of questions, by their numbers.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct Bits(Vec<u64>);

impl Bits {
    fn put(&mut self, n: usize) {
        if self.0.len() <= n / 64 {
            self.0.resize(n / 64 + 1, 0);
        }
        self.0[n / 64] |= 1 << (n % 64);
    }

    pub(super) fn add(&mut self, other: &Bits) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            *a |= b;
        }
    }

    fn word(&self, i: usize) -> u64 {
        self.0.get(i).copied().unwrap_or(0)
    }
}

/// The questions asked so far, and what each type replied to those it was asked.
#[derive(Default)]
pub(super) struct Replies {
    numbers: FxHashMap<Question, usize>,
    questions: Vec<Question>,
    /// Per type: the questions it was asked, and those it said yes to.
    of: FxHashMap<TyId, (Bits, Bits)>,
}

impl Replies {
    /// `root` replied `yes` to `q`; gives the number of `q`.
    pub(super) fn note(&mut self, root: TyId, q: Question, yes: bool, asked: &mut Bits) {
        let n = *self.numbers.entry(q).or_insert_with(|| {
            self.questions.push(q);
            self.questions.len() - 1
        });
        asked.put(n);
        let (known, said) = self.of.entry(root).or_default();
        known.put(n);
        if yes {
            said.put(n);
        }
    }

    /// Those of the questions `asked` that `root` says yes to, all of which it was asked.
    pub(super) fn yes(&self, root: TyId, asked: &Bits) -> Bits {
        let none = Bits::default();
        let said = self.of.get(&root).map_or(&none, |r| &r.1);
        Bits(
            (0..asked.0.len())
                .map(|i| asked.0[i] & said.word(i))
                .collect(),
        )
    }

    /// Does `root` reply to the questions `asked` as a type did that said yes to `yes` of them? It is
    /// asked those it was not asked before.
    pub(super) fn same(
        &mut self,
        cx: &mut Ctx,
        (root, memo): (TyId, &Memo),
        (asked, yes): (&Bits, &Bits),
    ) -> bool {
        let (known, said) = self.of.entry(root).or_default();
        for (i, &all) in asked.0.iter().enumerate() {
            crate::check_work::add_reply_word();
            // What it is known to say differently ends it before anything is asked.
            if (said.word(i) ^ yes.word(i)) & all & known.word(i) != 0 {
                return false;
            }
        }
        for (i, &all) in asked.0.iter().enumerate() {
            let mut left = all & !known.word(i);
            while left != 0 {
                let n = i * 64 + left.trailing_zeros() as usize;
                left &= left - 1;
                let says = self.questions[n].reply(cx, root, memo);
                known.put(n);
                if says {
                    said.put(n);
                }
                if says != (yes.word(i) & (1 << (n % 64)) != 0) {
                    return false;
                }
            }
        }
        true
    }
}
