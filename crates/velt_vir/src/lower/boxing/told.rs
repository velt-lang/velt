//! The facts' fields by name, for what a function told (record.rs).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::super::kept::About;
use super::super::tell::{Note, Notes, Table};
use super::super::{ice, Cx};
use super::{CycleKey, Facts};
use crate::vir::FuncId;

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
            reflect_names
            reflect_values
            reflect_hooks
            any_named_reads
            any_number
            contexts
            any_applies
            any_calls
            any_indexes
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
            list_any_write
            list_writes
            writes_asked
            list_cuts
            never_fns
            bared_fns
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

    /// How much each field holds, but for what is said per function ([`Told`]).
    fn sizes(&self) -> Vec<(&'static str, usize)> {
        macro_rules! sizes {
            ($($field:ident)*) => {{
                let Facts { $($field),* } = self;
                vec![$((stringify!($field), $field.size())),*]
            }};
        }
        with_fields!(sizes)
    }
}

/// Among the parts of an environment: it is looked into whatever it owns (`Cx::env_refers`).
const WATCHED: (TyId, bool) = (TyId(u32::MAX), true);

/// What a value of each function type may own: by the key it is made at, the parts of its closures' environments
/// ([`Cx::env_owned`]).
type EnvParts = FxHashMap<Option<CycleKey>, FxHashSet<(TyId, bool)>>;

/// How much a field of the facts holds. While a save's functions are lowered again nothing is taken out of one:
/// as much is the same.
trait Size {
    fn size(&self) -> usize;
}

impl<T: Eq + std::hash::Hash> Size for Notes<T> {
    fn size(&self) -> usize {
        self.len()
    }
}

impl Size for Note {
    fn size(&self) -> usize {
        self.told_as()
    }
}

impl<V> Size for Table<FuncId, V> {
    /// (A function lowered again says it again: compared by what it says.)
    fn size(&self) -> usize {
        0
    }
}

/// What the facts were before a save's functions were lowered again ([`Cx::told_since`]).
pub(in crate::lower) struct Told {
    sizes: Vec<(&'static str, usize)>,
    /// How many functions there were: of its own tuples and params a function says nothing to those there were
    /// before it, but by the counted types.
    functions: usize,
    tuple_writes: Table<FuncId, Vec<TyId>>,
    read_params: Table<FuncId, Vec<TyId>>,
    closure_envs: Notes<(Option<CycleKey>, DefId, Vec<TyId>)>,
    dyn_types: Notes<TyId>,
    dyn_held: Notes<TyId>,
    iface_impls: Notes<(DefId, u32, TyId)>,
    /// What those owned that the program no longer has ([`Cx::forget_gone`]): the functions there were are lowered
    /// for them.
    gone: EnvParts,
    #[cfg(debug_assertions)]
    all: Facts,
}

/// The facts that only the closing of the counted types reads, which are compared after it, and the diagnostics
/// made at the end of each splice.
const FOR_COUNTING: [&str; 29] = [
    "projections",
    "parts_out",
    "shares",
    "transfers",
    "tuple_copies",
    "identity",
    "identity_borrows",
    "upcasts",
    "instances_asked",
    "object_types",
    "dyn_to_any",
    "fns_asked",
    "set_fns",
    "weak_seeds",
    "weak_ref_seeds",
    "proxy_targets",
    "proxy_casts",
    "proxy_reads",
    "proxied",
    "array_view_targets",
    "record_view_targets",
    "tuple_view_targets",
    "tuple_view_sources",
    "item_views",
    "frozen_arrays",
    "fn_compared_keys",
    "generic_any_keys",
    "fn_edges",
    "fresh_made",
];

/// Those that are read besides to find what module state can reach (module_reach.rs), which is found again.
const FOR_REACH: [&str; 3] = ["captures", "vtable_types", "dyn_types"];

/// Those that say besides what values of any dynamic type and of an interface may hold: whether giving one up can
/// run the program's code (glue/drop_code.rs).
const HELD: [&str; 2] = ["dyn_held", "iface_impls"];

fn for_counting(field: &str) -> bool {
    FOR_COUNTING.contains(&field) || FOR_REACH.contains(&field) || HELD.contains(&field)
}

/// What was told since.
pub(in crate::lower) enum News {
    /// Nothing: the facts are those that were.
    Nothing,
    /// What no other function is lowered otherwise for.
    ForNone,
    /// Another function may be lowered otherwise for it.
    ForOthers(&'static str),
}

impl Cx<'_> {
    /// Forgets what was told of functions a reload's program no longer has. Was there any? With what the closures
    /// among them owned, by `old`, the version that had them.
    pub(in crate::lower) fn forget_gone(&mut self, old: Option<&hir::Program>) -> (bool, EnvParts) {
        let hir = self.hir;
        let here = |d: DefId| !matches!(hir.def(d), hir::Def::Absent);
        let gone: Vec<_> = (self.facts.closure_envs.iter())
            .filter(|(_, d, _)| !here(*d))
            .cloned()
            .collect();
        let owned = old.map_or_else(EnvParts::default, |old| {
            self.env_parts_in(gone, &|d| match old.defs.get(d.0 as usize) {
                Some(hir::Def::Fn(f)) => Some((f, old.closure_changes.contains_key(&d))),
                _ => None,
            })
        });
        let facts = &mut self.facts;
        let told = |f: &Facts| {
            [
                f.closure_envs.len(),
                f.fresh_made.len(),
                f.gens_ask.len(),
                f.gen_frames.len(),
            ]
        };
        let before = told(facts);
        facts.closure_envs.retain(|(_, d, _)| here(*d));
        facts.fresh_made.retain(|(d, ..)| here(*d));
        facts.gens_ask.retain(|d| here(*d));
        facts.gen_frames.retain(|(_, d, _)| here(*d));
        (told(facts) != before, owned)
    }

    /// The facts as they are, for [`Self::told_since`], with what [`Self::forget_gone`] gave.
    pub(in crate::lower) fn told(&self, gone: EnvParts) -> Told {
        Told {
            gone,
            sizes: self.facts.sizes(),
            functions: self.funcs.len(),
            tuple_writes: self.facts.fn_tuple_writes.clone(),
            read_params: self.facts.fn_read_params.clone(),
            closure_envs: self.facts.closure_envs.clone(),
            dyn_types: self.facts.dyn_types.clone(),
            dyn_held: self.facts.dyn_held.clone(),
            iface_impls: self.facts.iface_impls.clone(),
            #[cfg(debug_assertions)]
            all: self.facts.clone(),
        }
    }

    /// What was told since `before`: whether another function may be lowered otherwise for it. A closure
    /// more is no news where it changes neither answer about the values of its function type that is made of what they
    /// may own: whether giving one up can run the program's code (glue/drop_code.rs), and whether one refers to
    /// counted objects (refs.rs). (The counted types, which are compared apart, list the closures looked into.)
    /// Nor is a share, a copy or a transfer, a borrow through a container, or a part moved out of one, of a type that has
    /// none yet: those are for the counted types alone (`Cx::close_boxing`), which keep such a value alive while its
    /// container is counted.
    pub(in crate::lower) fn told_since(&mut self, before: Told) -> News {
        let facts = &self.facts;
        let new = |f: &FuncId| f.0 as usize >= before.functions;
        if !(facts.fn_tuple_writes).same_but(&before.tuple_writes, new) {
            return News::ForOthers("fn_tuple_writes");
        }
        if !(facts.fn_read_params).same_but(&before.read_params, new) {
            return News::ForOthers("fn_read_params");
        }
        let same_tuples = facts.fn_tuple_writes == before.tuple_writes
            && facts.fn_read_params == before.read_params;
        let (mut envs, mut counting) = (false, false);
        for (now, was) in facts.sizes().iter().zip(&before.sizes) {
            match now {
                now if now == was => {}
                ("closure_envs", _) => envs = true,
                (field, _) if for_counting(field) => counting = true,
                (field, _) => return News::ForOthers(field),
            }
        }
        #[cfg(debug_assertions)]
        self.assert_as_told(&before, (envs, counting));
        if self.more_held(&before) {
            return News::ForOthers("what dynamic values hold");
        }
        if !envs {
            return match same_tuples && !counting {
                true => News::Nothing,
                false => News::ForNone,
            };
        }
        let was = before.closure_envs;
        let new: Vec<_> = (self.facts.closure_envs.iter())
            .filter(|env| !was.contains(*env))
            .cloned()
            .collect();
        // Of the function types that have one more, what those there were own.
        let keys: FxHashSet<_> = new.iter().map(|(key, ..)| key.clone()).collect();
        let of_them = was.iter().filter(|(key, ..)| keys.contains(key));
        let mut was = self.env_parts(of_them.cloned().collect());
        // (A closure that captures something else is another one, and the one before is gone.)
        for (key, parts) in before.gone {
            was.entry(key).or_default().extend(parts);
        }
        let is = self.env_parts(new);
        let mut news = false;
        for (key, parts) in is {
            let had = was.get(&key).cloned().unwrap_or_default();
            // (No function of before asked about the values of a type that came with the save.)
            if had.is_empty() && self.only_new_types_have(key.as_ref()) {
                continue;
            }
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
        match news {
            true => News::ForOthers("closure_envs"),
            false => News::ForNone,
        }
    }

    /// Are the function types of `key` all such as came with the save (`Cx::known_types`)?
    fn only_new_types_have(&mut self, key: Option<&CycleKey>) -> bool {
        let Some(key) = key else { return false };
        (0..self.known_types as u32).map(TyId).all(|t| {
            if self.mentions_ph(t) {
                return true;
            }
            let function = matches!(self.raw_kind(t), TyKind::FnPtr { .. } | TyKind::Dyn(..));
            !function || self.cycle_key(t).as_ref() != Some(key)
        })
    }

    /// May giving up an `any`, or a value of some interface, run the program's code by what such values hold since
    /// `before`, and could not by what they held then?
    fn more_held(&mut self, before: &Told) -> bool {
        // By interface (`None`: any dynamic type), what is new and what was there.
        let mut held: FxHashMap<Option<DefId>, [Vec<TyId>; 2]> = FxHashMap::default();
        for &t in &self.facts.dyn_held {
            let was = usize::from(before.dyn_held.contains(&t));
            held.entry(None).or_default()[was].push(t);
        }
        for i in &self.facts.iface_impls {
            let was = usize::from(before.iface_impls.contains(i));
            held.entry(Some(i.0)).or_default()[was].push(i.2);
        }
        let (new, was): (Vec<_>, Vec<_>) = (held.into_values())
            .filter(|[new, _]| !new.is_empty())
            .map(|[new, was]| (new, was))
            .unzip();
        let runs: Vec<bool> = (new.iter())
            .map(|new| !self.drops_run_code(new).is_empty())
            .collect();
        if !runs.contains(&true) {
            return false;
        }
        // (What was there may hold a dynamic value itself: asked of what those held then.)
        let now = (
            std::mem::replace(&mut self.facts.dyn_held, before.dyn_held.clone()),
            std::mem::replace(&mut self.facts.iface_impls, before.iface_impls.clone()),
            std::mem::replace(&mut self.facts.closure_envs, before.closure_envs.clone()),
        );
        let ran = was.iter().map(|was| !self.drops_run_code(was).is_empty());
        let more = runs.into_iter().zip(ran).any(|(now, was)| now && !was);
        (
            self.facts.dyn_held,
            self.facts.iface_impls,
            self.facts.closure_envs,
        ) = now;
        more
    }

    /// Was something told since that says what module state can reach?
    pub(in crate::lower) fn told_of_reach(&self, before: &Told) -> bool {
        let now = self.facts.sizes();
        let mut both = now.iter().zip(&before.sizes);
        both.any(|(now, was)| now != was && FOR_REACH.contains(&now.0))
    }

    /// The functions that were told of a type that no `any` holds it, where one does since `before`
    /// (`Cx::held_as_any`); `Err`: what others are made of was. (What lists all such types is built last,
    /// `Cx::build_iface_glues`.)
    pub(in crate::lower) fn askers_of_held(&self, before: &Told) -> Result<Vec<FuncId>, String> {
        let held = self.facts.dyn_types.iter();
        let new = held.filter(|t| !before.dyn_types.contains(*t));
        let readers = new.filter_map(|t| self.readers.get(&About::Held(*t)));
        let of: Option<Vec<FuncId>> = readers.flatten().copied().collect();
        let mut of = of.ok_or("the edit changes what is held as `any`")?;
        of.sort_unstable();
        of.dedup();
        Ok(of)
    }

    /// The facts that hold as much as `before` are the same, but for the closures' environments (`envs`) and
    /// those of [`FOR_COUNTING`] (`counting`).
    #[cfg(debug_assertions)]
    fn assert_as_told(&self, before: &Told, (envs, counting): (bool, bool)) {
        macro_rules! compare {
            ($($field:ident)*) => {{
                let Facts { $($field),* } = &self.facts;
                $(
                    let per_function = ["fn_tuple_writes", "fn_read_params"].contains(&stringify!($field));
                    let grew = envs && stringify!($field) == "closure_envs"
                        || counting && for_counting(stringify!($field));
                    assert!(
                        per_function || grew || *$field == before.all.$field,
                        "ICE: `{}` holds as much as before and other facts",
                        stringify!($field)
                    );
                )*
            }};
        }
        with_fields!(compare)
    }

    /// Do the functions of `files` say the same of what the counted types are closed over, besides the facts, as in
    /// `old`: what their closures capture and what their generators hold?
    pub(in crate::lower) fn same_parts(
        &self,
        old: &hir::Program,
        files: &[velt_common::FileId],
    ) -> bool {
        let new = self.hir;
        // Which tuples a function writes in place is asked of those it calls (tuples.rs).
        if !self.facts.tuple_writes.is_empty() {
            return false;
        }
        let same = |d: DefId| match (old.defs.get(d.0 as usize), new.def(d)) {
            (Some(hir::Def::Fn(was)), hir::Def::Fn(f)) if files.contains(&f.span.file) => {
                let (a, b) = (&was.body.locals, &f.body.locals);
                let captured = |f: &hir::FnDef| -> Vec<_> {
                    let of = |c: &hir::Capture| (c.outer, c.inner, c.mode, c.share, c.counted);
                    f.captures.iter().map(of).collect()
                };
                a.len() == b.len()
                    && (a.iter().zip(b)).all(|(a, b)| a.ty == b.ty && a.weak == b.weak)
                    && captured(was) == captured(f)
            }
            (Some(hir::Def::Fn(_)), hir::Def::Fn(_)) => true,
            _ => false,
        };
        let closures = self.facts.closure_envs.iter().map(|(_, d, _)| *d);
        let generators = self.facts.gen_frames.iter().map(|(_, d, _)| *d);
        closures.chain(generators).all(same)
    }

    /// The counted types close over the facts to those there are ([`Self::same_parts`]), and what finding them
    /// writes is what the last time left.
    pub(in crate::lower) fn check_closed(&mut self) {
        let kept = (
            self.facts.clone(),
            self.shared_locks.clone(),
            self.share_from.clone(),
        );
        let next = self.close_boxing();
        if next != self.boxing {
            let changes = self.boxing.changes(&next);
            ice(format_args!(
                "the edit counts other types unseen: {changes}"
            ));
        }
        if (&self.shared_locks, &self.share_from) != (&kept.1, &kept.2) {
            ice("the edit shares other types unseen");
        }
        (self.facts, self.shared_locks, self.share_from) = kept;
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
        let hir = self.hir;
        self.env_parts_in(envs, &|d| match hir.def(d) {
            hir::Def::Fn(f) => Some((f, hir.closure_changes().get(&d).is_some())),
            _ => None,
        })
    }

    /// [`Self::env_parts`] of the closures that `of` gives, each with whether it changes what it captures.
    fn env_parts_in<'p>(
        &mut self,
        envs: Vec<(Option<CycleKey>, DefId, Vec<TyId>)>,
        of: &dyn Fn(DefId) -> Option<(&'p hir::FnDef, bool)>,
    ) -> EnvParts {
        let mut out = EnvParts::default();
        for (key, d, targs) in envs {
            let Some((f, changes)) = of(d) else {
                continue;
            };
            let mut parts = self.owned_by(f, &targs);
            if changes {
                parts.push(WATCHED);
            }
            out.entry(key).or_default().extend(parts);
        }
        out
    }
}
