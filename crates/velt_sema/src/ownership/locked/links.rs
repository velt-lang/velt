//! Which variables of a body may be, or hold, a part of which others: what is stored into one is
//! in the others too. `const xs = b.errors` (a getter that gives out the object's own array) is a
//! part of `b`, so after `xs.push(v.p)` a part of the locked value is in `b`; and so it is after
//! `b.errors.push(v.p)`, which names no variable but `b` (#6783).
//!
//! What a call returns may be any of its arguments or a part of one (its own array, an element,
//! the object itself). A new object (`new Bag(xs)`, a literal, a call that returns a new one) only
//! holds what it was made of: a store into the object itself is not one into those, a store into
//! a part of it (`h.rows[0].push(x)`) may be.

use std::hash::Hash;

use rustc_hash::{FxHashMap, FxHashSet};

use super::gives::{held, Sums};
use super::regions::{children, Facts};
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId};

/// What a variable is of another.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Link {
    /// The same object.
    Same,
    /// That object or a part of it.
    Part,
    /// A new object that may hold it or a part of it.
    Holds,
}

/// The links of the variables `K`.
pub(super) struct Links<K> {
    of: FxHashMap<K, FxHashSet<(K, Link)>>,
    /// How many there are.
    made: usize,
}

impl<K> Default for Links<K> {
    fn default() -> Self {
        Links {
            of: FxHashMap::default(),
            made: 0,
        }
    }
}

/// What [`Links::stored`] was already followed for: a store into a variable, or into a part of it,
/// of what reaches the parameters `u64`, with how many links there were then.
pub(super) struct Followed<K>(FxHashMap<(K, bool), (u64, usize)>);

impl<K> Default for Followed<K> {
    fn default() -> Self {
        Followed(FxHashMap::default())
    }
}

impl<K: Copy + Eq + Hash> Followed<K> {
    /// May a store of what reaches `b` into `k` (`part`: into a part of it) tell more than those
    /// followed before? Not when it reaches nothing, nor when the same was stored there and no
    /// link was made since.
    pub(super) fn tells_more(&mut self, links: &Links<K>, k: K, part: bool, b: u64) -> bool {
        if b == 0 {
            return false;
        }
        let (was, at) = self.0.entry((k, part)).or_default();
        if *at != links.made {
            (*was, *at) = (0, links.made);
        }
        let more = b & !*was != 0;
        *was |= b;
        more
    }
}

impl<K: Copy + Eq + Hash> Links<K> {
    /// `k` is `link` of `of`; `true` when that is new.
    pub(super) fn add(&mut self, k: K, link: Link, of: K) -> bool {
        let new = k != of && self.of.entry(k).or_default().insert((of, link));
        self.made += usize::from(new);
        new
    }

    /// The variables that a store into `k` may be a store into, `k` first. `part`: into a part of
    /// what `k` holds, not into the object itself.
    pub(super) fn stored(&self, k: K, part: bool) -> Vec<K> {
        let mut seen: FxHashSet<(K, bool)> = FxHashSet::default();
        let mut todo = vec![(k, part)];
        let mut out = vec![];
        while let Some((k, part)) = todo.pop() {
            if !seen.insert((k, part)) {
                continue;
            }
            if !seen.contains(&(k, !part)) {
                out.push(k);
            }
            for &(to, link) in self.of.get(&k).into_iter().flatten() {
                match link {
                    Link::Same => todo.push((to, part)),
                    Link::Part => todo.push((to, true)),
                    Link::Holds if part => todo.push((to, true)),
                    Link::Holds => {}
                }
            }
        }
        crate::check_work::add_lock_steps(seen.len() as u64);
        out
    }
}

/// The variables that `e`'s value may be, be a part of or hold a part of (what
/// `super::regions::reach` asks about); `captured`: the variables a closure captures.
pub(super) fn sources<F: Facts + ?Sized>(
    cx: &mut F,
    sums: &Sums,
    e: &Expr,
    captured: &dyn Fn(DefId) -> Vec<LocalId>,
    out: &mut Vec<LocalId>,
) {
    if cx.inert(e.ty) {
        return;
    }
    match &e.kind {
        E::Local(l, _) => out.push(*l),
        E::Closure(n) => out.extend(captured(*n)),
        E::Block(b) => b
            .value
            .iter()
            .for_each(|v| sources(cx, sums, v, captured, out)),
        E::If { then, els, .. } => {
            sources(cx, sums, then, captured, out);
            sources(cx, sums, els, captured, out);
        }
        E::Match { arms, .. } => {
            for a in arms {
                sources(cx, sums, &a.body, captured, out);
            }
        }
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Clone),
            ..
        } => {}
        E::Call {
            callee: Callee::Def(g, _),
            ..
        } if Some(*g) == cx.structured_clone() => {}
        E::Call {
            callee: Callee::Def(g, _),
            args,
        } => match held(cx, sums, *g, args, captured) {
            Some((of, vars)) => {
                out.extend(vars);
                of.iter().for_each(|a| sources(cx, sums, a, captured, out));
            }
            None => args
                .iter()
                .for_each(|a| sources(cx, sums, a, captured, out)),
        },
        _ => {
            let mut kids = vec![];
            children(e, &mut kids);
            kids.iter()
                .for_each(|k| sources(cx, sums, k, captured, out));
        }
    }
}

/// Is `e` what a call or a choice gives, not a place: something a store may go into all the same?
pub(super) fn given(e: &Expr) -> bool {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(i),
            ..
        } => !matches!(i, Intrinsic::Share | Intrinsic::Clone | Intrinsic::Transfer),
        E::Call { .. } | E::If { .. } | E::Match { .. } | E::Block(_) => true,
        E::Upcast(x) | E::ToDyn { expr: x, .. } => given(x),
        _ => false,
    }
}

/// How what `e` gives is linked to its [`sources`], when no more is known of a call than that it
/// may return its arguments.
pub(super) fn link_of(e: &Expr) -> Link {
    match &e.kind {
        E::Local(..) => Link::Same,
        E::New { .. } | E::ArrayLit(_) | E::AdtLit { .. } | E::Tuple(_) => Link::Holds,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => args.first().map_or(Link::Part, link_of),
        E::Upcast(x) | E::ToDyn { expr: x, .. } | E::WrapSome(x) => link_of(x),
        _ => Link::Part,
    }
}
