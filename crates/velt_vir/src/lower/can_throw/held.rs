//! What an `any` holds ([`CanThrow::held`]): a call through one throws where a function does that an
//! `any` of the program can hold, or a member of what one holds. A call refused (no function, no such
//! member) leaves the function too in a program with a `catch`, where each such call counts
//! (`Solver::catches`); in any other it ends the program.

use velt_common::Span;
use velt_sema::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, TyKind};

use super::super::frame_envs::children;
use super::solve::{Node, Solver};
use super::{fill, may_throw};

/// Is `e` a call through an `any`, or, at the same place, the conversion of what one gives?
pub(super) fn is_any_call(e: &Expr, at: Span) -> bool {
    if e.span != at {
        return false;
    }
    if let E::Call { callee, .. } = &e.kind {
        return matches!(callee, Callee::Intrinsic(I::AnyCall | I::AnyApply));
    }
    let mut found = false;
    children(e, &mut |x| found |= is_any_call(x, at));
    found
}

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
        for (i, d) in p.defs.iter().enumerate() {
            if matches!(d, Def::Fn(f) if f.name.starts_with(THIS_FN)) {
                self.edge(Node::Fn(DefId(i as u32)), Node::Held);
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
