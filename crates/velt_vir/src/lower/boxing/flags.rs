//! What is known of the whole program as flags, most of them about values held as `any`.

use velt_sema::hir::{TyId, TyKind};

use super::Boxing;
use crate::lower::Cx;

impl Cx<'_> {
    /// Adds what this pass's facts say of the program as a whole to `next`.
    pub(super) fn close_flags(&mut self, next: &mut Boxing) {
        // A function that may get properties through `any` needs an identity to carry them
        // (any_fn_props.rs): in a program that writes through `any` and holds functions there.
        let fn_props = self.facts.any_set.get() && self.holds_fns();
        let callables = self.holds_callables();
        next.callable_anys |= callables;
        next.fn_identity |= self.facts.fn_compared.get() || fn_props;
        // Wrappers of an `any` lead back to it without an identity of every other function.
        next.fn_wrappers |= (next.fn_identity.get() || callables) && self.facts.fn_wrapper.get();
        next.rest_wrappers |= self.facts.rest_wrapper.get() && self.facts.rest_unwrap.get();
        next.fn_props |= fn_props;
        next.generic_any |= self.facts.generic_any.get();
        next.any_identity |= self.facts.any_identity.get();
        next.any_writes |= self.facts.any_set.get();
        next.any_try_writes |= self.facts.any_try_set.get();
        next.any_members |= self.facts.any_member_call.get();
        next.any_has |= self.facts.any_has.get();
        next.shared_fns |= self.facts.shared_fns.get();
        next.cycle_walks |= self.facts.cycle_walks.get();
        next.any_delete |= self.facts.any_delete.get();
        next.array_owners |= self.facts.array_owners.get();
        next.any_keys |= self.facts.any_keys.get();
        next.any_reflect |= self.facts.any_reflect.get();
        next.any_named_reads |= self.facts.any_named_reads.get();
        next.any_number |= self.facts.any_number.get();
        next.any_applies |= self.facts.any_applies.get();
        next.any_promise_types |= (self.facts.dyn_types.iter())
            .filter(|t| matches!(self.kind(**t), TyKind::Promise(..)))
            .nth(1)
            .is_some();
        let held: Vec<TyId> = self.facts.dyn_types.iter().copied().collect();
        next.any_never_calls |= held.into_iter().any(|t| self.never_call(t));
    }

    /// Does this pass hold a function as an `any`?
    pub(super) fn holds_fns(&self) -> bool {
        (self.facts.dyn_types.iter())
            .any(|t| matches!(self.kind(*t), TyKind::FnPtr { .. } | TyKind::Closure(_)))
    }
}
