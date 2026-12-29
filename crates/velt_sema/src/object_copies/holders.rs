//! [`super::holds_by`] asked of many types (#5221): a check with thousands of pairs of types asks
//! the same of each type of a pair, so what a type holds is walked once, not once per pair.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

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
                self.todo.extend(value_parts(cx, x));
            }
        }
        true
    }
}

/// [`held_parts`] of a value on its own: a function shows what it gives, not the arguments it is
/// given (converted from an `any` where it is held as one), but what it gives a function it is
/// given.
pub(crate) fn value_parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let TyKind::FnPtr {
        params,
        ret,
        throws,
        ..
    } = cx.ty.kind(t)
    else {
        return held_parts(cx, t);
    };
    let mut parts = vec![*ret, *throws];
    for &p in params {
        if let TyKind::FnPtr { params, .. } = cx.ty.kind(cx.ty.opt_payload(p).unwrap_or(p)) {
            parts.extend(params);
        }
    }
    parts
}

/// The types of what a value of type `t` holds itself: its elements, members or fields.
pub(super) fn held_parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    crate::check_work::add_held_type();
    // A brand (a record view, `crate::index_signatures`) holds what its base holds.
    if let Some(base) = cx.brand_base(t) {
        return vec![base];
    }
    let kind = cx.ty.kind(t).clone();
    // Its fields never end: the program is refused for it (`crate::expansive_types`).
    if matches!(&kind, TyKind::Adt(d, args) if cx.cut_growing(*d, args)) {
        return vec![];
    }
    let mut parts = crate::types::contents(&kind);
    // A function or a promise that says nothing of errors names the one type they all have: that
    // it holds such an error, and what is in it, isn't said (#7066).
    if let TyKind::FnPtr { throws: e, .. } | TyKind::Promise(_, e) = &kind {
        if cx.ty.table.one_error == Some(*e) {
            parts.pop();
        }
    }
    if let Some(members) = cx.union_members(t) {
        parts.extend(members);
    }
    if let TyKind::Adt(d, args) = kind {
        let fields: Vec<TyId> = cx
            .adt(d)
            .map(|a| a.fields.iter().map(|f| f.ty).collect())
            .unwrap_or_default();
        parts.extend(fields.into_iter().map(|f| cx.subst(f, &args)));
    }
    parts
}
