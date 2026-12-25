//! [`super::holds_by`] asked of many types (#5221): a check with thousands of pairs of types asks
//! the same of each type of a pair, so what a type holds is walked once, not once per pair.

use rustc_hash::{FxHashMap, FxHashSet};

use super::held_parts;
use crate::ctx::Ctx;
use crate::hir::TyId;

/// Which types can hold one that a test accepts (`is`, the same test for one `Holders`).
#[derive(Default, Clone)]
pub(crate) struct Holders(FxHashMap<TyId, bool>);

impl Holders {
    /// [`super::holds_by`] of `t`.
    pub(crate) fn holds(
        &mut self,
        cx: &mut Ctx,
        t: TyId,
        is: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
    ) -> bool {
        if let Some(&known) = self.0.get(&t) {
            return known;
        }
        // Every type reached from `t` whose answer isn't known, with the types that hold it:
        // those of one accepted hold it too, and none of the others does.
        let mut reached = vec![t];
        let mut held_by: FxHashMap<TyId, Vec<TyId>> = FxHashMap::default();
        held_by.insert(t, vec![]);
        let (mut at, mut yes) = (0, vec![]);
        while let Some(&x) = reached.get(at) {
            at += 1;
            if is(cx, x) {
                yes.push(x);
                continue;
            }
            for p in held_parts(cx, x) {
                match self.0.get(&p) {
                    Some(true) => yes.push(x),
                    Some(false) => {}
                    None => held_by
                        .entry(p)
                        .or_insert_with(|| {
                            reached.push(p);
                            vec![]
                        })
                        .push(x),
                }
            }
        }
        while let Some(x) = yes.pop() {
            if self.0.insert(x, true) != Some(true) {
                yes.extend(held_by.get(&x).into_iter().flatten());
            }
        }
        for x in reached {
            self.0.entry(x).or_insert(false);
        }
        self.0.get(&t).copied().unwrap_or(false)
    }
}

/// What values of some types can hold, found as far as it is asked for.
pub(crate) struct Held {
    todo: Vec<TyId>,
    seen: FxHashSet<TyId>,
    /// The types found, error-set variables aside (`Ctx::plain_type`).
    plain: FxHashSet<TyId>,
}

impl Held {
    pub(crate) fn of(types: &[TyId]) -> Held {
        Held {
            todo: types.iter().rev().copied().collect(),
            seen: FxHashSet::default(),
            plain: FxHashSet::default(),
        }
    }

    /// Can one of them hold a `t`, error-set variables aside?
    pub(crate) fn has(&mut self, cx: &mut Ctx, t: TyId) -> bool {
        let t = cx.plain_type(t);
        while !self.plain.contains(&t) {
            let Some(x) = self.todo.pop() else {
                return false;
            };
            if self.seen.insert(x) {
                self.plain.insert(cx.plain_type(x));
                self.todo.extend(held_parts(cx, x));
            }
        }
        true
    }
}
