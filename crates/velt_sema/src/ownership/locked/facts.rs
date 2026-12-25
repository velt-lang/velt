//! The facts about a body's types ([`Facts`]) asked of `Ctx` once per type: the walk of a summary
//! asks about the type of every expression, as often as the body is walked and for each call around
//! it, while a program has few types next to that.

use super::regions::{Facts, TypeFacts};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// `Ctx`, with what it answered before.
pub(super) struct Asked<'a, 'm> {
    pub(super) cx: &'a mut Ctx<'m>,
    pub(super) known: &'a mut TypeFacts,
}

impl Facts for Asked<'_, '_> {
    fn inert(&mut self, t: TyId) -> bool {
        *(self.known.inert.entry(t)).or_insert_with(|| {
            crate::check_work::add_lock_steps(1);
            Facts::inert(self.cx, t)
        })
    }

    fn holds_promise(&mut self, t: TyId) -> bool {
        *(self.known.promise.entry(t)).or_insert_with(|| {
            crate::check_work::add_lock_steps(1);
            Facts::holds_promise(self.cx, t)
        })
    }

    fn holds_shared(&mut self, t: TyId) -> bool {
        *(self.known.shared.entry(t)).or_insert_with(|| {
            crate::check_work::add_lock_steps(1);
            Facts::holds_shared(self.cx, t)
        })
    }

    fn structured_clone(&self) -> Option<DefId> {
        Facts::structured_clone(self.known)
    }

    fn results(&mut self, g: DefId) -> super::gives::Results {
        Facts::results(self.cx, g)
    }
}
