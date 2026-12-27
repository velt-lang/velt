//! Does a lock's callback change what one of its captures reaches (`super::super::locked`)? One it changes
//! only under another name (`const u = it; u.n = 9`) is captured as one it reads, and taken along
//! into the lock it would be changed in a copy, where something else holds the object (#7820).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{FnDef, LocalId};

use super::changes::{Root, Roots};
use super::settled::Asking;
use super::WholeProgram;

/// The answers kept from one callback to the next.
#[derive(Default)]
pub(crate) struct LockChanges(Option<Asking>);

impl LockChanges {
    /// May callback `f` change what its capture `inner` reaches? A change that isn't sure counts.
    pub(crate) fn of(&mut self, cx: &mut Ctx, f: &FnDef, inner: LocalId) -> bool {
        let ask = (self.0).get_or_insert_with(|| Asking::new(&WholeProgram::literals(cx)));
        let ty = f.body.locals[inner.0 as usize].ty;
        let root = Root { local: inner, ty };
        let roots = Roots::from_iter([(inner, (root, true))]);
        let none = (&FxHashSet::default(), &FxHashMap::default());
        ask.changes(cx, f, &roots, none)
    }
}
