//! Whether a function changes a parameter ([`super::changes::callee_changes`]), kept from one closure
//! to the next (`super::record`): a program's closures call into the same functions, and each
//! walked all of them again (#7066).
//!
//! What a walk finds is a change wherever it started. That it finds none is only known once
//! nothing is left out of it: a function that calls itself, through others or not, is walked while
//! the answer for it is still open, and the ones on the way read "none so far". So "none" is kept
//! when the first of such a cycle is done and found none either; where that one does find a
//! change, the others are forgotten and walked again when they are asked for.
//!
//! The answer depends on the type of the captured value, by what that may hold ([`can_hold`]): a program
//! whose classes each keep the same state, and whose closures each capture one of them, asked about
//! every function once per class. So it is asked first about a value that may hold anything
//! ([`changes_kept`]).
//!
//! [`can_hold`]: super::held_types::can_hold

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef, TyId};

use super::changes::{changes, param_changes, Memo, Roots, MAX_DEPTH};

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

/// [`super::changes::callee_changes`] with answers kept. Where a value that may hold anything (an
/// `any`) is not changed, none is, whatever its type. Every such question comes before the one it
/// answers, so that a change settled for one type is settled for the `any` as well.
pub(super) fn changes_kept(
    cx: &mut Ctx,
    (d, i, direct, root): Key,
    depth: u32,
    memo: &mut Memo,
) -> Option<String> {
    // Not where only a known change counts: an `any` is then not taken to hold the value.
    let any = cx.any_type().filter(|&any| !memo.exact && any != root);
    let Some(any) = any else {
        return asked(cx, (d, i, direct, root), depth, memo);
    };
    // A function is told apart from what holds one (`super::reach::reaches`), an `any` is not.
    if super::held_types::holds_any(cx, root, memo) && !super::types::fn_like(cx, root) {
        return asked(cx, (d, i, direct, any), depth, memo);
    }
    asked(cx, (d, i, true, any), depth, memo)?;
    asked(cx, (d, i, direct, root), depth, memo)
}

/// Is it settled before this walk ([`Memo::before`]) that there is no change for `key`: for the value's
/// own type, or for one that may hold anything?
pub(super) fn settled_unchanged(cx: &mut Ctx, key: Key, memo: &Memo) -> bool {
    let Some(s) = &memo.before else { return false };
    let (d, i, direct, _) = key;
    let any = cx.any_type().filter(|_| !memo.exact);
    s.unchanged(&key)
        || any.is_some_and(|any| {
            s.unchanged(&(d, i, true, any)) || !direct && s.unchanged(&(d, i, false, any))
        })
}

/// Does a walk end `depth` calls down? With [`Memo::deep`] only where the stack does.
pub(super) fn too_deep(cx: &Ctx, depth: u32, memo: &Memo) -> bool {
    match memo.deep {
        true => crate::body::returns::stack_exhausted(cx),
        false => depth > MAX_DEPTH,
    }
}

fn asked(cx: &mut Ctx, key: Key, depth: u32, memo: &mut Memo) -> Option<String> {
    let too_deep = too_deep(cx, depth, memo);
    let s = memo.settled.as_mut()?;
    if let Some(r) = s.known(&key) {
        return r;
    }
    if too_deep {
        s.cut();
        return None;
    }
    s.enter(key);
    let r = param_changes(cx, key, depth, memo);
    if let Some(s) = &mut memo.settled {
        s.leave(r.clone());
    }
    r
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
