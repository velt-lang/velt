//! What an `any` holds ([`CanThrow::held`]): does a function throw that an `any` of the program can hold,
//! or a member of what one holds? The slots of an `any` carry its error then. (A call through one always
//! counts as throwing: it may be refused, and no list of who takes that error is complete.)

use velt_sema::hir::{Def, DefId, TyKind};

use super::solve::{Node, Solver};
use super::{fill, may_throw};

/// The start of the names of std's `ThisFn`'s methods, what a method of an object literal held as
/// `any` is.
const THIS_FN: &str = concat!(velt_common::std_item!(lang_this_fn, "ThisFn"), ".");

impl Solver<'_, '_> {
    /// What makes [`Node::Held`] throw, by the types an `any` can hold (`Program::any_held`). Of a
    /// proxy it can be any trap.
    pub(super) fn held(&mut self) {
        let p = self.p;
        let Some(held) = p.any_held.as_ref().filter(|_| !self.proxies) else {
            return self.yes(Node::Held);
        };
        // A method of an object literal is held in std's `ThisFn` (velt_vir this_fn.rs), which refuses
        // a `this` or an argument its function can't take.
        for i in 0..p.defs.len() {
            let d = DefId(i as u32);
            if matches!(p.def(d), Def::Fn(f) if !self.is_calm(d) && f.name.starts_with(THIS_FN)) {
                self.edge(Node::Fn(d), Node::Held);
            }
        }
        for &t in held {
            match *self.types.kind(t) {
                TyKind::Closure(d) => self.holds(d),
                TyKind::Adt(d, _) => {
                    let members = p.dyn_members.iter().filter_map(|m| m.get(&d)).flatten();
                    members.for_each(|m| self.holds(m.def));
                }
                _ => {
                    let t = fill(self.types, t, &vec![]);
                    if may_throw(self.types, t) {
                        self.value(t, 0);
                        self.edge(Node::Value(t), Node::Held);
                    }
                }
            }
        }
    }

    /// An `any` may hold the function `d`, at whatever type arguments.
    fn holds(&mut self, d: DefId) {
        match self.by.contains_key(&Node::Fn(d)) {
            true => self.yes(Node::Held),
            false => self.edge(Node::Fn(d), Node::Held),
        }
    }
}
