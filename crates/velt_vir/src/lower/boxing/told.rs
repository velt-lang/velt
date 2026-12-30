//! The facts' fields by name, for what a function told (record.rs).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{DefId, TyId};

use super::super::Cx;
use super::{CycleKey, Facts};

/// Every field of [`Facts`]; one that is left out doesn't compile.
macro_rules! with_fields {
    ($what:ident) => {
        $what! {
            shares
            projections
            parts_out
            identity
            any_identity
            upcasts
            identity_borrows
            tuple_writes
            tuple_copies
            fn_tuple_writes
            fn_read_params
            transfers
            fn_compared
            fn_wrapper
            rest_wrapper
            rest_unwrap
            fn_compared_keys
            glue_compared
            generic_any_keys
            fn_edges
            fresh_made
            generic_any
            any_set
            any_try_set
            any_member_call
            any_has
            shared_fns
            cycle_walks
            any_delete
            array_owners
            any_keys
            any_reflect
            any_named_reads
            any_number
            contexts
            any_applies
            set_fns
            any_call_keys
            any_write_keys
            captures
            instances_asked
            vtable_types
            weak_seeds
            weak_ref_seeds
            weak_object
            dyn_types
            fn_held
            dyn_held
            fns_asked
            object_types
            object_from_dyn
            dyn_to_any
            proxy_new
            proxy_targets
            proxied
            proxied_any
            proxy_casts
            proxy_reads
            array_view_targets
            item_views
            record_view_targets
            record_shaped_targets
            tuple_view_targets
            tuple_view_sources
            unmet
            lock_values
            read_indirect
            made_in_read
            made_asked
            read_asks
            gens_ask
            closure_envs
            iface_impls
            alloc_sites
            gen_frames
            frozen_arrays
            never_fns
        }
    };
}

impl Facts {
    /// The place and the name of every field, for record.rs.
    pub(in crate::lower) fn fields(&self) -> Vec<(usize, &'static str)> {
        macro_rules! places {
            ($($field:ident)*) => {{
                let Facts { $($field),* } = self;
                vec![$((std::ptr::from_ref($field).cast::<u8>() as usize, stringify!($field))),*]
            }};
        }
        with_fields!(places)
    }

    /// The first field that is another in `other`.
    fn other_in(&self, other: &Facts) -> Option<&'static str> {
        macro_rules! compare {
            ($($field:ident)*) => {{
                let Facts { $($field),* } = self;
                $(if *$field != other.$field {
                    return Some(stringify!($field));
                })*
                None
            }};
        }
        with_fields!(compare)
    }
}

/// Among the parts of an environment: it is looked into whatever it owns (`Cx::env_refers`).
const WATCHED: (TyId, bool) = (TyId(u32::MAX), true);

/// What a value of each function type may own: by the key it is made at, the parts of its closures' environments
/// ([`Cx::env_owned`]).
type EnvParts = FxHashMap<Option<CycleKey>, FxHashSet<(TyId, bool)>>;

impl Cx<'_> {
    /// Forgets what was told of functions a reload's program no longer has.
    pub(in crate::lower) fn forget_gone(&mut self) {
        let hir = self.hir;
        let here = |d: DefId| !matches!(hir.def(d), velt_sema::hir::Def::Absent);
        let facts = &mut self.facts;
        facts.closure_envs.retain(|(_, d, _)| here(*d));
        facts.fresh_made.retain(|(d, ..)| here(*d));
        facts.gens_ask.retain(|d| here(*d));
        facts.gen_frames.retain(|(_, d, _)| here(*d));
    }

    /// Was nothing at all told since `before`, which comes as for [`Self::told_since`]?
    pub(in crate::lower) fn told_nothing(&self, (before, functions): &(Facts, usize)) -> bool {
        self.funcs.len() == *functions && self.facts.other_in(before).is_none()
    }

    /// What was told since `before` for which another function may be lowered otherwise, if something was. A closure
    /// more is no news where it changes neither answer about the values of its function type that is made of what they
    /// may own: whether giving one up can run the program's code (glue/drop_code.rs), and whether one refers to
    /// counted objects (refs.rs). (The counted types, which are compared apart, list the closures looked into.)
    /// `before` comes with how many functions there were: of its own tuples and params a function says nothing to
    /// those there were before it, but by the counted types.
    pub(in crate::lower) fn told_since(
        &mut self,
        (mut before, functions): (Facts, usize),
    ) -> Option<&'static str> {
        let new = |f: &crate::vir::FuncId| f.0 as usize >= functions;
        let tuples = (self.facts.fn_tuple_writes).same_but(&before.fn_tuple_writes, new)
            && (self.facts.fn_read_params).same_but(&before.fn_read_params, new);
        let now = std::mem::take(&mut self.facts.closure_envs);
        let was = std::mem::take(&mut before.closure_envs);
        if tuples {
            before
                .fn_tuple_writes
                .clone_from(&self.facts.fn_tuple_writes);
            before.fn_read_params.clone_from(&self.facts.fn_read_params);
        }
        let other = self.facts.other_in(&before);
        self.facts.closure_envs = now;
        if other.is_some() || self.facts.closure_envs == was {
            return other;
        }
        let was = self.env_parts(was.iter().cloned().collect());
        let is = self.env_parts(self.facts.closure_envs.iter().cloned().collect());
        let mut news = false;
        for (key, parts) in is {
            let had = was.get(&key).cloned().unwrap_or_default();
            let new: Vec<_> = parts.difference(&had).copied().collect();
            for part in new {
                let (runs, refers) = self.says_of_owner(part);
                let mut said = (false, false);
                for of in had.iter().map(|had| self.says_of_owner(*had)) {
                    said = (said.0 || of.0, said.1 || of.1);
                }
                news |= runs && !said.0 || refers && !said.1;
            }
        }
        news.then_some("closure_envs")
    }

    /// Of a value that owns `part`: can giving it up run the program's code, and does it refer to counted objects?
    fn says_of_owner(&mut self, part: (TyId, bool)) -> (bool, bool) {
        if part == WATCHED {
            return (false, true);
        }
        (
            self.drops_run_code(&[part.0]).contains(&part.0),
            self.refers(part.0),
        )
    }

    fn env_parts(&mut self, envs: Vec<(Option<CycleKey>, DefId, Vec<TyId>)>) -> EnvParts {
        let mut out = EnvParts::default();
        for (key, d, targs) in envs {
            let mut parts = self.env_owned(d, &targs);
            if self.hir.closure_changes().get(&d).is_some() {
                parts.push(WATCHED);
            }
            out.entry(key).or_default().extend(parts);
        }
        out
    }
}
