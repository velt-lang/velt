//! Whether a function changes a parameter ([`super::changes::callee_changes`]), kept from one closure
//! to the next (`super::record`): a program's closures call into the same functions, and each
//! walked all of them again (#7066).
//!
//! What a walk finds is a change wherever it started. That it finds none is only known once
//! nothing is left out of it: a function that calls itself, through others or not, is walked while
//! the answer for it is still open, and the ones on the way read "none so far". So "none" is kept
//! when the first of such a cycle is done and found none either; where that one does find a
//! change, the others are forgotten and walked again when they are asked for.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::targets::Literals;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef, LocalId, TyId};

use super::changes::{changes, Memo, Roots};

/// The function, the parameter, whether the argument may be the captured value itself, and that
/// value's type.
pub(super) type Key = (DefId, usize, bool, TyId);

/// A walk under way.
struct Walk {
    key: Key,
    /// The outermost walk that an answer "none so far" was read of, by its position: they count
    /// from the outermost, 1. 0 where a walk was cut short, whose "none" is never kept.
    on: usize,
    /// How many were in [`Settled::open`] when it started.
    open: usize,
}

/// What was asked, answered and is being walked.
#[derive(Default)]
pub(super) struct Settled {
    done: FxHashMap<Key, Option<String>>,
    walking: Vec<Walk>,
    at: FxHashMap<Key, usize>,
    /// The walks that found none and read one still under way: which, in the order they ended.
    open: Vec<Key>,
    opened: FxHashMap<Key, usize>,
}

impl Settled {
    /// The answer for `key`, or none so far where it is open.
    pub(super) fn known(&mut self, key: &Key) -> Option<Option<String>> {
        if let Some(r) = self.done.get(key) {
            return Some(r.clone());
        }
        let on = (self.at.get(key))
            .or_else(|| self.opened.get(key))
            .copied()?;
        self.read(on);
        Some(None)
    }

    /// Is it settled that there is no change for `key`?
    pub(super) fn unchanged(&self, key: &Key) -> bool {
        matches!(self.done.get(key), Some(None))
    }

    /// The walk under way was cut short.
    pub(super) fn cut(&mut self) {
        self.read(0);
    }

    fn read(&mut self, on: usize) {
        if let Some(w) = self.walking.last_mut() {
            w.on = w.on.min(on);
        }
    }

    pub(super) fn enter(&mut self, key: Key) {
        self.walking.push(Walk {
            key,
            on: usize::MAX,
            open: self.open.len(),
        });
        self.at.insert(key, self.walking.len());
    }

    /// The innermost walk ended with `r`.
    pub(super) fn leave(&mut self, r: Option<String>) {
        let me = self.walking.len();
        let Some(Walk { key, on, open }) = self.walking.pop() else {
            return;
        };
        self.at.remove(&key);
        // Those that ended open within this walk. They read it, or one it is within.
        let outermost = self.walking.is_empty();
        match r {
            None if on < me && !outermost => {
                for k in &self.open[open..] {
                    if let Some(o) = self.opened.get_mut(k) {
                        *o = on.min(*o);
                    }
                }
                self.open.push(key);
                self.opened.insert(key, on);
                self.read(on);
            }
            _ => {
                let none = r.is_none() && on >= me;
                for k in self.open.drain(open..) {
                    self.opened.remove(&k);
                    if none {
                        self.done.insert(k, None);
                    }
                }
                if none || r.is_some() {
                    self.done.insert(key, r);
                }
            }
        }
    }
}

/// What the checks that report an error ask with first, one for all the bodies they look at
/// ([`any_change`]).
pub(super) fn asking(lits: &std::rc::Rc<super::targets::Literals>) -> Memo {
    Memo {
        lits: lits.clone(),
        held: true,
        settled: Some(Default::default()),
        ..Memo::default()
    }
}

/// What the workers' checks ask of each body they look at.
pub(super) struct Asking {
    /// As if any field might hold what is stored nowhere: that finds every change there is and
    /// more, and the fields are read from the whole program (`super::fed`).
    any: Memo,
    /// With the fields known, once a body needs it.
    sure: Option<Memo>,
}

impl Asking {
    pub(super) fn new(lits: &Rc<Literals>) -> Asking {
        Asking {
            any: Memo {
                any_field: true,
                ..asking(lits)
            },
            sure: None,
        }
    }

    /// Do the locals `roots` of body `f` reach a value that is changed ([`any_change`])? With the
    /// `modeless` ones and the constants that hold functions ([`Memo::fns`]).
    pub(super) fn changes(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        roots: &Roots,
        (modeless, fns): (&FxHashSet<LocalId>, &FxHashMap<LocalId, DefId>),
    ) -> bool {
        let asked = |cx: &mut Ctx, ask: &mut Memo| {
            ask.modeless.clone_from(modeless);
            ask.fns.clone_from(fns);
            any_change(cx, f, roots, ask)
        };
        if !asked(cx, &mut self.any) {
            return false;
        }
        let lits = self.any.lits.clone();
        let sure = self.sure.get_or_insert_with(|| {
            // Where a new value may get one of the app's: `c.vars` of `new Ctx(app)` is its own.
            let code: Vec<DefId> = (cx.unit_fns().into_iter())
                .filter(|&d| !cx.modules[cx.fn_info(d).module].is_std)
                .collect();
            let keyed = super::keyed::keyed_fields(cx, &lits, &code);
            Memo {
                fed: Rc::new(super::WholeProgram::fed(cx, keyed.keys().copied())),
                types: self.any.types.clone(),
                ..asking(&lits)
            }
        });
        asked(cx, sure)
    }

    /// The memory of the walk for the error, of a body that changes something.
    pub(super) fn memo(&self, every: bool) -> Memo {
        let of = self.sure.as_ref().unwrap_or(&self.any);
        Memo {
            lits: of.lits.clone(),
            types: of.types.clone(),
            held: true,
            every,
            fed: of.fed.clone(),
            modeless: of.modeless.clone(),
            fns: of.fns.clone(),
            ..Memo::default()
        }
    }
}

/// Do the locals `roots` of body `f` reach a value that is changed? The walks of `ask`, whose
/// answers are kept, find every change that one with a memory of its own does
/// ([`super::changes::changes`]): where they find none, that one needn't look.
pub(super) fn any_change(cx: &mut Ctx, f: &FnDef, roots: &Roots, ask: &mut Memo) -> bool {
    let mut found = vec![];
    changes(cx, f, roots, &FxHashMap::default(), 0, ask, &mut found);
    !found.is_empty()
}

/// The body of `d` to walk while the context is asked. Taken out of it, so that the walk of one
/// being walked ends there; a copy where answers are kept (`Memo::settled`): they are for a walk
/// that starts anywhere, and may not depend on which bodies were out.
pub(super) fn body(cx: &mut Ctx, d: DefId, memo: &Memo) -> Option<FnDef> {
    let at = d.0 as usize;
    match memo.settled.is_some() {
        true => match &cx.defs[at] {
            Some(Def::Fn(f)) => Some(f.clone()),
            _ => None,
        },
        false => match cx.defs[at].take() {
            Some(Def::Fn(f)) => Some(f),
            other => {
                cx.defs[at] = other;
                None
            }
        },
    }
}

/// Puts back what [`body`] took out.
pub(super) fn give_back(cx: &mut Ctx, d: DefId, f: FnDef, memo: &Memo) {
    if memo.settled.is_none() {
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(d: u32) -> Key {
        (DefId(d), 0, true, TyId(0))
    }

    /// Answers `key(d)` as `callee_changes` does in a program where function `d` calls `calls[d]`
    /// and those in `writes` change their parameter.
    fn ask(s: &mut Settled, calls: &[&[u32]], writes: &[u32], d: u32, walks: &mut usize) -> bool {
        if let Some(r) = s.known(&key(d)) {
            return r.is_some();
        }
        *walks += 1;
        s.enter(key(d));
        let found = calls[d as usize]
            .iter()
            .any(|&c| ask(s, calls, writes, c, walks))
            || writes.contains(&d);
        s.leave(found.then(String::new));
        found
    }

    /// Every function that reaches a write, by whatever way, whichever is asked first.
    #[test]
    fn no_change_is_missed_through_a_cycle() {
        let calls: [&[u32]; 7] = [&[1], &[2, 4], &[1, 3], &[0], &[5], &[4], &[5, 2]];
        for w in 0..7 {
            let reaches = |d: u32| {
                let (mut seen, mut work) = (vec![], vec![d]);
                while let Some(x) = work.pop() {
                    if !seen.contains(&x) {
                        seen.push(x);
                        work.extend(calls[x as usize]);
                    }
                }
                seen.contains(&w)
            };
            for first in 0..7 {
                let mut s = Settled::default();
                for d in (first..7).chain(0..first) {
                    let got = ask(&mut s, &calls, &[w], d, &mut 0);
                    assert_eq!(
                        got,
                        reaches(d),
                        "function {d}, asked from {first}, {w} writes"
                    );
                }
            }
        }
    }

    /// A cycle without a change is walked once, whoever asks.
    #[test]
    fn a_cycle_is_walked_once() {
        let calls: [&[u32]; 4] = [&[1], &[2], &[0], &[1]];
        let (mut s, mut walks) = (Settled::default(), 0);
        for d in 0..4 {
            assert!(!ask(&mut s, &calls, &[], d, &mut walks));
        }
        assert_eq!(walks, 4);
    }
}
