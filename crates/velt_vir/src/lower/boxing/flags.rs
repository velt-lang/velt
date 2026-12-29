//! What is known of the whole program as flags, most of them about values held as `any`.

use velt_sema::hir::{TyId, TyKind};

use super::seed::flags;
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

    /// What this pass asked for of the things that bring a part of std with them, for the program's
    /// next build ([`outgrown`]): what the program's own code did, which can't be there for a seed
    /// alone, as what std's code and glue do can; the flags that anything asked for; and whether there
    /// is an `RwLock`, for which functions are built a second time (read mode).
    pub(in crate::lower) fn asks(&mut self) -> Vec<bool> {
        // (Its flags alone are read, and the types a program begins with set none.)
        let mut own = Boxing::default();
        self.close_flags(&mut own);
        let f = &self.facts;
        let asks = [
            f.any_set,
            f.any_try_set,
            f.any_member_call,
            f.any_has,
            f.any_delete,
            f.any_keys,
            f.any_reflect,
            f.any_named_reads,
            f.any_number,
            f.any_applies,
            f.any_identity,
            f.generic_any,
            f.fn_held,
            f.fn_compared,
            f.fn_wrapper,
            f.rest_unwrap,
            f.shared_fns,
            f.cycle_walks,
            f.array_owners,
        ];
        (asks.iter().map(|a| a.by_own_code()))
            .chain(flags(&own))
            .chain([!self.facts.lock_values.is_empty()])
            .collect()
    }
}

/// Whether the program doesn't do any more what brought a part of std into a build that started from
/// another one: 1 MB of code for functions held as `any`, in a program that has none now. `was`: what
/// the last build asked for ([`Cx::asks`]), `is`: this one. The next build then starts from nothing,
/// so that part stays for one build.
///
/// A class that lost its only sharing isn't told by it, and stays longer (`crate::lower_started`).
pub(in crate::lower) fn outgrown(was: &[bool], is: &[bool]) -> bool {
    was.iter().zip(is).any(|(was, is)| *was && !is)
}
