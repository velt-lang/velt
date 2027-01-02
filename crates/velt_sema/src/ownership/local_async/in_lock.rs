//! Does a lock's callback change what one of its captures reaches (`super::super::locked`)? One it changes
//! only under another name (`const u = it; u.n = 9`) is captured as one it reads, and taken along
//! into the lock it would be changed in a copy, where something else holds the object (#7820).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{FnDef, LocalId};

use super::changes::{changes, Root, Roots};
use super::settled::Asking;
use super::WholeProgram;

/// The answers kept from one callback to the next.
#[derive(Default)]
pub(crate) struct LockChanges(Option<Asking>);

impl LockChanges {
    /// Where callback `f` may change what its capture `inner` reaches, and whether it does so itself, not in
    /// a function it calls: a change that isn't sure counts.
    pub(crate) fn of(&mut self, cx: &mut Ctx, f: &FnDef, inner: LocalId) -> Vec<(Span, bool)> {
        let ask = (self.0).get_or_insert_with(|| Asking::new(&WholeProgram::literals(cx)));
        let ty = f.body.locals[inner.0 as usize].ty;
        let root = Root { local: inner, ty };
        let roots = Roots::from_iter([(inner, (root, true))]);
        let none = (&FxHashSet::default(), &FxHashMap::default());
        if !ask.changes(cx, f, &roots, none) {
            return vec![];
        }
        let mut found = vec![];
        let mut memo = ask.memo(true);
        changes(
            cx,
            f,
            &roots,
            &FxHashMap::default(),
            0,
            &mut memo,
            &mut found,
        );
        // (What the first walk found and this one didn't is somewhere in it.)
        match found.is_empty() {
            true => vec![(f.span, false)],
            false => found.into_iter().map(|x| (x.1, x.3.is_none())).collect(),
        }
    }
}
