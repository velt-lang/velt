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
//! An answer is kept with what the walk asked about the type of the captured value
//! (`super::replies`), and is that of every type with the same replies.

use std::cell::RefCell;

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::targets::Literals;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnDef, LocalId, TyId};

use super::changes::{changes, param_changes, Found, Memo, Roots, MAX_DEPTH};
use super::replies::{Bits, Question, Replies};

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
    /// What it asked about the captured value's type, and those it is made of did.
    asked: RefCell<Bits>,
    /// It, or one it is made of, looked [`Settled::sideways`].
    side: bool,
    /// How many calls down it started, and the most it went.
    depth: u32,
    deepest: u32,
}

/// An answer, for each type that says yes to `yes` of the questions `asked`, and no to the others.
struct Answer {
    asked: Bits,
    yes: Bits,
    change: Option<String>,
    /// How many calls further down its walk went.
    height: u32,
    /// Its walk looked [`Settled::sideways`].
    side: bool,
}

/// How many answers of a function other types are compared with. Where most types reply differently,
/// more would only cost: each then has its own walk, as if none were shared.
const SHARED: usize = 16;

/// What was asked, answered and is being walked.
#[derive(Default)]
pub(super) struct Settled {
    done: FxHashMap<(DefId, usize, bool), Vec<Answer>>,
    /// The answer in `done` that a type was found to get, by its place there.
    by_type: RefCell<FxHashMap<Key, usize>>,
    replies: RefCell<Replies>,
    walking: Vec<Walk>,
    at: FxHashMap<Key, usize>,
    /// The walks that found none and read one still under way: which, in the order they ended.
    open: Vec<Key>,
    opened: FxHashMap<Key, usize>,
    /// A walk that is in no function called looked [`Settled::sideways`].
    side: bool,
    /// Was a walk cut short? With [`Memo::deep`] the stack did that, and nothing of the way down is
    /// kept: the walks after it end at [`MAX_DEPTH`], or each would go down there again.
    was_cut: bool,
}

impl Settled {
    /// The walk under way asked the captured value's type `root` `q`.
    pub(super) fn ask(&self, root: TyId, q: Question, yes: bool) {
        // One that is in no function called yet is kept for no other closure.
        if let Some(w) = self.walking.last() {
            debug_assert_eq!(w.key.3, root, "ICE: a walk asks about another value's type");
            let mut replies = self.replies.borrow_mut();
            replies.note(root, q, yes, &mut w.asked.borrow_mut());
        }
    }

    /// The place in `done` of the answer for `key`.
    fn answer(&self, cx: &mut Ctx, key: &Key, depth: u32, memo: &Memo) -> Option<usize> {
        if let Some(&n) = self.by_type.borrow().get(key) {
            return Some(n);
        }
        // With `exact` more is asked of the type than the questions kept.
        if memo.exact || memo.alone {
            return None;
        }
        let (d, i, direct, root) = *key;
        let answers = self.done.get(&(d, i, direct))?;
        let mut replies = self.replies.borrow_mut();
        // A change that this type's own walk would end before is none for it.
        let near = |a: &Answer| memo.deep || a.change.is_none() || depth + a.height <= MAX_DEPTH;
        let n = (answers.iter().take(SHARED))
            .position(|a| near(a) && replies.same(cx, (root, memo), (&a.asked, &a.yes)))?;
        self.by_type.borrow_mut().insert(*key, n);
        Some(n)
    }

    /// The answer for `key`, or none so far where it is open.
    fn known(&mut self, key: &Key, depth: u32, answer: Option<usize>) -> Option<Option<String>> {
        if let Some(n) = answer {
            let a = &self.done[&(key.0, key.1, key.2)][n];
            if let Some(w) = self.walking.last_mut() {
                w.asked.borrow_mut().add(&a.asked);
                w.deepest = w.deepest.max(depth + a.height);
                w.side |= a.side;
            } else {
                self.side |= a.side;
            }
            return Some(a.change.clone());
        }
        let on = (self.at.get(key))
            .or_else(|| self.opened.get(key))
            .copied()?;
        self.read(on);
        Some(None)
    }

    /// Is it settled that there is no change for `key`?
    pub(super) fn unchanged(&self, cx: &mut Ctx, key: &Key, depth: u32, memo: &Memo) -> bool {
        let n = self.answer(cx, key, depth, memo);
        n.is_some_and(|n| self.done[&(key.0, key.1, key.2)][n].change.is_none())
    }

    /// `change` is the answer for `key`, whose walk asked `asked`.
    fn keep(&mut self, key: Key, asked: &Bits, change: Option<String>, height: u32, side: bool) {
        let yes = self.replies.borrow().yes(key.3, asked);
        let answers = self.done.entry((key.0, key.1, key.2)).or_default();
        self.by_type.borrow_mut().insert(key, answers.len());
        answers.push(Answer {
            asked: asked.clone(),
            yes,
            change,
            height,
            side,
        });
    }

    /// The walk under way is in a closure `depth` calls down.
    pub(super) fn went(&mut self, depth: u32) {
        if let Some(w) = self.walking.last_mut() {
            w.deepest = w.deepest.max(depth);
        }
    }

    /// The walk under way goes on in functions the code it is in doesn't name: those of the program's
    /// function values that fit a call, or those its object literals store in a field.
    pub(super) fn sideways(&mut self) {
        match self.walking.last_mut() {
            Some(w) => w.side = true,
            None => self.side = true,
        }
    }

    /// Did a walk look sideways since this was asked?
    pub(super) fn looked_sideways(&mut self) -> bool {
        std::mem::take(&mut self.side)
    }

    /// Was a walk cut short, whose "none" may be wrong?
    pub(super) fn was_cut(&self) -> bool {
        self.was_cut
    }

    /// The walk under way was cut short.
    pub(super) fn cut(&mut self) {
        self.was_cut = true;
        self.read(0);
    }

    fn read(&mut self, on: usize) {
        if let Some(w) = self.walking.last_mut() {
            w.on = w.on.min(on);
        }
    }

    pub(super) fn enter(&mut self, key: Key, depth: u32) {
        self.walking.push(Walk {
            key,
            on: usize::MAX,
            open: self.open.len(),
            asked: RefCell::default(),
            side: false,
            depth,
            deepest: depth,
        });
        self.at.insert(key, self.walking.len());
    }

    /// The innermost walk ended with `r`.
    pub(super) fn leave(&mut self, r: Option<String>) {
        let me = self.walking.len();
        let Some(Walk {
            key,
            on,
            open,
            asked,
            side,
            depth,
            deepest,
        }) = self.walking.pop()
        else {
            return;
        };
        let asked = asked.into_inner();
        // The one it is within is made of it.
        if let Some(w) = self.walking.last_mut() {
            w.asked.borrow_mut().add(&asked);
            w.side |= side;
        } else {
            self.side |= side;
        }
        self.went(deepest);
        let height = deepest - depth;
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
                for k in self.open.split_off(open) {
                    self.opened.remove(&k);
                    // It read some of what this one is made of.
                    if none {
                        self.keep(k, &asked, None, height, side);
                    }
                }
                if none || r.is_some() {
                    self.keep(key, &asked, r, height, side);
                }
            }
        }
    }
}

/// Is each answer that another type gave compared with a walk ([`Memo::checked`])? For the compiler's
/// tests: `VELT_CHANGES_CHECK=1`.
pub(super) fn checks() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    cfg!(debug_assertions) && *ON.get_or_init(|| std::env::var_os("VELT_CHANGES_CHECK").is_some())
}

/// Does a walk end `depth` calls down? With [`Memo::deep`] only where the stack does, until it did.
pub(super) fn too_deep(cx: &Ctx, depth: u32, memo: &Memo) -> bool {
    let was_cut = memo.settled.as_ref().is_some_and(|s| s.was_cut);
    match memo.deep && !was_cut {
        true => crate::body::returns::stack_exhausted(cx),
        false => depth > MAX_DEPTH,
    }
}

/// [`super::changes::callee_changes`] with answers kept.
pub(super) fn changes_kept(cx: &mut Ctx, key: Key, depth: u32, memo: &mut Memo) -> Option<String> {
    let too_deep = too_deep(cx, depth, memo);
    let answer = (memo.settled.as_ref()).and_then(|s| s.answer(cx, &key, depth, memo));
    if let Some(n) = answer.filter(|_| memo.checked && !memo.alone) {
        check_shared(cx, key, depth, n, memo);
    }
    let s = memo.settled.as_mut()?;
    if let Some(r) = s.known(&key, depth, answer) {
        return r;
    }
    if too_deep {
        s.cut();
        return memo.whole.then(|| "…".to_string());
    }
    s.enter(key, depth);
    let r = param_changes(cx, key, depth, memo);
    if let Some(s) = &mut memo.settled {
        s.leave(r.clone());
    }
    r
}

/// Stops the compiler where the answer `n` for `key` is not that of a walk for its own type
/// ([`Memo::checked`]).
fn check_shared(cx: &mut Ctx, key: Key, depth: u32, n: usize, memo: &Memo) {
    let shared =
        (memo.settled.as_ref()).and_then(|s| s.done[&(key.0, key.1, key.2)][n].change.clone());
    let mut own = Memo {
        fresh: Default::default(),
        fed: memo.fed.clone(),
        fed_sites: memo.fed_sites.clone(),
        lits: memo.lits.clone(),
        types: memo.types.clone(),
        settled: Some(Default::default()),
        held: memo.held,
        any_field: memo.any_field,
        deep: memo.deep,
        whole: memo.whole,
        certain: memo.certain,
        exact: memo.exact,
        alone: true,
        ..Memo::default()
    };
    let walked = changes_kept(cx, key, depth, &mut own);
    // One that the stack ended may have missed the change.
    if own.settled.is_some_and(|s| s.was_cut) {
        return;
    }
    let name = &cx.fn_info(key.0).name;
    // Not where: in a recursion that depends on the function it was entered by.
    assert!(
        walked.is_some() == shared.is_some(),
        "ICE: what `{name}` changes of its argument {} is {shared:?} for another type, {walked:?} for its own",
        key.1
    );
}

/// What the checks that report an error ask with first, one for all the bodies they look at
/// ([`any_change`]).
pub(super) fn asking(lits: &std::rc::Rc<super::targets::Literals>) -> Memo {
    Memo {
        lits: lits.clone(),
        held: true,
        checked: checks(),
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

    /// [`new`](Self::new), where only a walk that saw everything says no ([`Memo::whole`]).
    pub(super) fn whole(lits: &Rc<Literals>) -> Asking {
        let mut ask = Asking::new(lits);
        ask.any.whole = true;
        ask
    }

    /// [`new`](Self::new), where only a change that is certain to be one counts ([`Memo::certain`]).
    pub(super) fn certain(lits: &Rc<Literals>) -> Asking {
        let mut ask = Asking::new(lits);
        (ask.any.certain, ask.any.exact) = (true, true);
        ask
    }

    /// Do the locals `roots` of body `f` reach a value that is changed ([`any_change`])? With the
    /// `modeless` ones and the constants that hold functions ([`Memo::fns`]).
    pub(super) fn changes(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        roots: &Roots,
        named: (&FxHashSet<LocalId>, &FxHashMap<LocalId, DefId>),
    ) -> bool {
        self.change(cx, f, roots, named).is_some()
    }

    /// The first change of [`changes`](Self::changes).
    pub(super) fn change(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        roots: &Roots,
        (modeless, fns): (&FxHashSet<LocalId>, &FxHashMap<LocalId, DefId>),
    ) -> Option<Found> {
        let asked = |cx: &mut Ctx, ask: &mut Memo| {
            ask.modeless.clone_from(modeless);
            ask.fns.clone_from(fns);
            first_change(cx, f, roots, ask)
        };
        asked(cx, &mut self.any)?;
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
                whole: self.any.whole,
                certain: self.any.certain,
                exact: self.any.exact,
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
    first_change(cx, f, roots, ask).is_some()
}

/// The first change of [`any_change`].
fn first_change(cx: &mut Ctx, f: &FnDef, roots: &Roots, ask: &mut Memo) -> Option<Found> {
    let mut found = vec![];
    changes(cx, f, roots, &FxHashMap::default(), 0, ask, &mut found);
    found.into_iter().next()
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
        let answer = s.by_type.borrow().get(&key(d)).copied();
        if let Some(r) = s.known(&key(d), 0, answer) {
            return r.is_some();
        }
        *walks += 1;
        s.enter(key(d), 0);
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

    /// A walk cut short finds no change, which is not kept: neither of the function it ended in nor of
    /// those on the way there.
    #[test]
    fn what_a_walk_cut_short_found_is_not_known() {
        let mut s = Settled::default();
        s.enter(key(0), 0);
        s.enter(key(1), 1);
        s.enter(key(2), 2);
        s.leave(None);
        s.enter(key(3), 2);
        s.cut();
        s.leave(None);
        s.leave(None);
        s.leave(None);
        let mut known = |d| {
            let answer = s.by_type.borrow().get(&key(d)).copied();
            s.known(&key(d), 0, answer)
        };
        assert_eq!([0, 1, 3].map(&mut known), [None, None, None]);
        // Done before the end was met.
        assert_eq!(known(2), Some(None));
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
