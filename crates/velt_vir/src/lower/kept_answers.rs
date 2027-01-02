//! What a splice (`kept.rs`) does with the answers lowering keeps between functions: the answers
//! about one function, or about the whole program, that it computed once and read while it
//! lowered other functions. Callers in files the edit leaves alone keep code built with the old
//! answers, so every memo of `Cx` and `Layouts` has a rule, one of three.
//!
//! **Taken out, answered anew from the new program, and compared** (a different answer lowers
//! the program whole); the answers a function's body decides:
//! - `quiet`: whether a function runs user code (quiet.rs), from its body and its callees'.
//! - `lazy_returns`: whether a synchronous function returns a call's promise unstarted
//!   (async_fn/lazy_return.rs), from its body and its callees'.
//! - `lazy_hands`: which promises it returns so (async_fn/hand.rs), from the same; transitive, so
//!   the whole map is compared.
//! - `cpu_checks.known`: whether a call is a CPU check this build answers (cpu_checks.rs), from
//!   the body of a function that only returns checks; transitive, so the whole map is compared.
//! - `plain_returns`: whether a function only returns tuples it has just made (plain_tuples.rs),
//!   from its body and its callees'; transitive as well.
//! - `asyncs`: an async function's state (async_fn/), from its body.
//! - `lay.envs`: a closure's environment (layout.rs), from its captures.
//! - `by_ref_params`: the closures whose scalar params are passed by pointer (async_fn/sync.rs).
//! - `fn_writes`, `callee_stores`, `assigned_fields`, `reassigned_slots`, `field_writes`,
//!   `key_orders`: what functions store, what code assigns and the order literals write keys
//!   in (write_effects.rs, replaceable.rs, index_order.rs, module_state.rs, key_order.rs), from
//!   every body.
//!   A function that stores something else is the one difference that doesn't lower the program
//!   whole: the functions that read its answer, or were built with one made of it, are lowered
//!   again (`readers`).
//! - `callers_captures`: which captures of a closure are variables of the code outside every `read`
//!   (glue/transfer_env.rs), from the closures it is written in. Its glue, which goes by that, is
//!   lowered again where a save puts the same closure elsewhere.
//! - `value_params`: the params that may reach a function value (`velt_sema::value_params`), from
//!   every body. Who was built with another answer is lowered again too.
//! - `boxing.interior`: the types borrowed inside a counted object. One question goes by it
//!   (`Cx::unique_refs`), and who asked it of a type that is among them now is lowered again.
//! - `captured_types`: the types closures capture (clone_ring.rs), from every closure, and `rings`, what was said
//!   of a type by them: who asked about one that is told otherwise is lowered again.
//! - `refs`: which types' values refer to counted objects (boxing/refs.rs), from the captures of
//!   every closure.
//! - `no_await_steps` (passes.rs): whether nothing can observe an `await` step, from the runtime
//!   functions the program calls; a splice that calls an observer where the kept program had
//!   none is refused. (An edit that removes the last observer keeps the steps a cold build
//!   leaves out: nothing can observe them, so the program does the same, with more code.)
//! - `sched_tasks` with the declared start and spawn runtime functions (`reaches_tasks`),
//!   `sched_used` (`module_sched`: module state through the executor's hooks), the static
//!   atomics the code uses (`statics_used`: the release `_Gstatics_drop` registered in
//!   `velt_main`), `facts`, `boxing` (kept.rs `relower`): whether a task is started, whether the
//!   program runs on the executor, what lowering learned of the program, the counted types.
//!
//! **Taken out** and stored again when asked: `tables` of the edited files (kept.rs `relower`), whose
//! data the functions that name them hold: a save that changes a table names the files of these too.
//!
//! **Taken out** and found again in the new program when asked: `known_calls`, by the address and
//! the place of each call (known_calls.rs).
//!
//! `velt_main` (entry.rs) is the one function a splice never builds again, so its inputs are
//! named here: `reaches_tasks` (compared), `no_await_steps` (refused when
//! it would change), the module state's slots (declarations), and `main`'s
//! own signature (warm sema compares interfaces), and the statics table it registers
//! (`statics_used`). The other code built once per program is
//! built again by every splice: the function
//! tables and the function releasing the static atomics. (Removing the last start keeps a root
//! task whose scheduler has nothing to run: the same output.)
//!
//! **Taken out**, made again for the edited function alone, which only the edited files'
//! functions name: `lay.value_wraps` (an async function's promise wrapper, from its state),
//! `lay.gen_tables` (a generator's table, of its functions).
//!
//! **Read again for the edited code alone** (reread.rs), and compared: `reassigned_slots`,
//! `assigned_fields`, `field_writes` and `value_params` keep what each definition says, and
//! `callee_nodes` what each callee does by itself, of which `callee_stores` are made.
//!
//! **Made of the implementations** (`hir::Program::impls`): `iface_impls`, `impl_indexes`, `lay.adapters`,
//! `dyn_modes_memo`. A save may add some, of types that are new with them: kept_impls.rs forgets the first two
//! of their interfaces, compares the others, and who asked for all of an interface's is lowered again.
//!
//! **Made of the program's views** (`hir::Program::object_views`): `walked`. A save may add types whose objects
//! are viewed: kept_views.rs.
//!
//! **Made of the types whose objects have keys another type lacks** (`hir::Program::extra_sources`): `extra_order`,
//! likewise (extra_order.rs).
//!
//! **Depends only on declarations, the types, std or the options**, which a body edit leaves
//! alone (warm sema refuses an edit of a declaration, and compares the interfaces and
//! implementations):
//! - `tracked`, `tracked_size`: caller-tracking is decided for std functions only.
//! - `static_atomics`, `module_desc`: from the module globals and the slots sema gave
//!   them (a changed slot is a changed declaration).
//! - `new_tags`, `ext_memo`, `exists_memo`, `own_clones`, `honoured_clones`, `dispose_types`, `value_ids`,
//!   `anon`, `answered_shapes`, `rejecting`, `shapes`, `reaches_fn_memo`, `reenters_memo`: from types, `extend` blocks and class
//!   methods.
//! - `fn_replaceable_memo`: from types and `hir::Program::code_written`, which the interface check
//!   compares with the declarations.
//! - `generated_canon`: `hir::Program::generated`, which warm sema keeps equal.
//! - `literal_returns`: never asked in a dev build (apart_returns.rs).
//! - `lay.class_texts`, `lay.kind_displays`: empty in a dev build (class_ids/texts.rs).
//! - `glue_slots`: a dev build keeps every table entry (`GlueSlots::keep_all`).
//! - `lay` but the five above: layouts per type and class hierarchy (`value`, `views`,
//!   `objs`, `boxes`, `headers`, `extended`, `endless`, `class_ids`, `class_displays`, `empty_display`,
//!   `fn_wrapper_env`, `fn_hidden_wrapper_env`, `array`, `text`,
//!   `closure`, `dyn_value`, `poll_cx`, `all_wrap`, `settle_wraps`, `race_boxes`, `widen_boxes`,
//!   `adopt_boxes`, `vtables`, `slot_tables`, `generic_slots`, `drop_memo`, `fields_of`, `foreign`).
//! - `prelude_proxy`, `view_fn`, `std_fns`, `prelude_error`, `prelude_type_error`,
//!   `tla_marks`, `ffi_hooks`: std's definitions. (`prelude_defs`, the prelude's definitions by
//!   name, `name_numbers`, and `hook_externs`, the declared functions by symbol, borrow the program's names: a
//!   splice starts them again, as it does `fn_views`, the program's callback conversions.)
//! - `c_symbols`, `c_globals`, `reg_slot_agg`, `fut_header`:
//!   `declare` items and C layouts.
//! - `types`, `aggs`, `externs`, `extern_map`, `statics`, `static_map`, `str_objects`, `shapes_made`,
//!   `watch_descs`, `str_box_words`, `key_tables`, `text_tables`,
//!   `symbol_records`, `numbered`, `callees`, `callee_ids`: tables keyed by content, which only
//!   grow.
//! - `cell_checks`, `lock_checks`, `heap_hooks`, `heap_checks`, `target`, `jit`, `finds_keys_in_tables`, `facts_only`: the options and the pass.
//! - `locs`: source locations, from the source map and std's root; handed from pass to pass
//!   (passes.rs `Handed`).
//!
//! **Brought up to date at each use**: `held_types`, from `facts.dyn_types` (held_types.rs).
//!
//! **Brought up to date in the splice**: `was_unique` (`Cx::reached_otherwise`).
//!
//! **Lowering's own state** of the functions it builds, rebuilt with them or emptied once a
//! pass ends: `funcs`, `work_map`, `queue`, `held` (module state's accesses until `velt_main`
//! is built; empty in a kept lowering), `statics_table` (taken once the release is filled in), `iface_glues`, `fn_tables`, `building`,
//! `built_log`, `unique_params`, `declared_unique`, `deferred`, `deferred_new`, `versioned`,
//! `cur_*`, `user_site`, `fn_sites`, `inst` (its sites), `closure_parents` (each closure's entry
//! is forgotten, and written again when it is made again), `debug`, `map_fields`, `unwinding`, `forms`.
//! And what feeds
//! diagnostics (any one refuses the splice): `unavailable`, `unreduced`, `c_clashes`,
//! `c_clashes_reported`, `std_calls`, `nothing_clashes`, `too_large`, `atomic_copies`, `share_sites`,
//! `shared_locks`, `share_from`, `inst`'s filled and written object types.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DefId, TyId};

use super::super::boxing::refs::RefsMemo;
use super::super::glue::find_callers_captures;
use super::super::record::between;
use super::super::{
    async_fn, clone_ring, index_order, key_order, quiet, replaceable, write_effects, Cx,
};
use super::Edited;
use crate::vir;

/// What [`Cx::forget_answers`] took out.
pub(super) struct Asked {
    quiet: Vec<((DefId, quiet::Quiet), bool)>,
    lazy_returns: Vec<(DefId, bool)>,
    lazy_hands: FxHashMap<DefId, u32>,
    states: Vec<((DefId, Vec<TyId>), Shape)>,
    envs: Vec<((DefId, Vec<TyId>), Shape)>,
    by_ref: FxHashSet<(DefId, Vec<TyId>)>,
    cpu_checks: FxHashMap<DefId, Option<bool>>,
    plain_returns: Vec<(DefId, bool)>,
    callers_captures: FxHashMap<DefId, Vec<u32>>,
    /// The runtime functions that observe `await` steps the program called (`no_await_steps`).
    observers: usize,
    /// `None`: kept, as only literals changed.
    whole: Option<Whole>,
    /// What was edited.
    files: Edited,
    /// The interfaces that have more implementations, and the types others are viewed at (kept_impls.rs,
    /// kept_views.rs).
    more: Vec<About>,
}

/// The whole-program answers, as they were.
#[derive(Default)]
struct Whole {
    captured_types: Option<FxHashSet<TyId>>,
    key_orders: Option<key_order::KeyOrders>,
    /// Where they are others.
    fn_writes: Option<write_effects::FnWrites>,
    /// How many definitions the program had.
    defs: usize,
    fields_named: Option<index_order::Named>,
    reached: Vec<(About, u64)>,
    field_writes: Option<std::rc::Rc<replaceable::FieldWrites>>,
    callee_stores: FxHashMap<u32, Option<std::rc::Rc<super::super::callee_stores::Stores>>>,
    refs: RefsMemo,
}

/// What code outside a function reads of a layout it owns (an async function's state, a
/// closure's environment): size, alignment, and each field's offset and type (an aggregate by
/// its name and size), with, for a state, where each input goes and the result's type.
#[derive(PartialEq)]
struct Shape {
    size: u32,
    align: u32,
    fields: Vec<(String, u32)>,
    inputs: Vec<Option<u32>>,
    result: Option<vir::Ty>,
}

/// An answer about what one function writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::lower) enum About {
    /// `Cx::summary_of` the callee with this id.
    Stores(u32),
    /// `Cx::fn_writes_of` this function.
    Writes(DefId, bool),
    /// `Cx::place_names_field` of this field.
    Assigned(DefId, u32),
    /// `Cx::value_param_bits_of` a call of this function with so many arguments.
    Reaches(DefId, u32),
    /// `Cx::field_written_as` of a field of this type.
    Written(TyId, u32, bool),
    /// `Cx::referring_closures` of this function type.
    Traced(TyId),
    /// `Cx::loose_may_write` of one.
    LooseWrites(TyId, u32),
    /// `Cx::unique_refs` of this type, where it said yes.
    Unique(TyId),
    /// `Cx::impls_of` this interface.
    Impls(DefId),
    /// `Cx::extra_tags`.
    Tags,
    /// `Cx::extra_sources` of this type.
    Sources(TyId),
    /// `Cx::proxy_traced_as`.
    ProxyTraced,
    /// `Cx::held_as_any` of this type, where it said no.
    Held(TyId),
    /// `Cx::clone_rings` of this type.
    Rings(TyId),
    /// Which objects are viewed at this type (any_view.rs, any_kept.rs).
    Views(TyId),
    /// None of the kept ones: the body itself (atomic_held.rs `may_free_atomics`).
    Body(DefId),
    /// `glue::callers_captures` of this closure.
    Callers(DefId),
}

impl Cx<'_> {
    /// The function being built reads the answer `about`: a reload in which it is another lowers
    /// the function again ([`Self::same_answers`]).
    pub(in crate::lower) fn note_reader(&mut self, about: About) {
        // Only a program that is kept has reloads.
        if self.glue_slots.keep_all {
            let reader = self.glue_slots.being_built();
            self.readers.entry(about).or_default().insert(reader);
        }
    }

    /// [`Self::note_reader`] of an answer that others are made of, which any function may read later.
    pub(in crate::lower) fn note_read_by_all(&mut self, about: About) {
        if self.glue_slots.keep_all {
            self.readers.entry(about).or_default().insert(None);
        }
    }

    /// The answer `about` a field's writes, by those there are now.
    fn writes_answer(&mut self, about: About) -> Option<bool> {
        match about {
            About::Written(t, i, moves) => Some(self.find_field_written(t, i, moves)),
            About::LooseWrites(t, i) => Some(self.find_loose_write(t, i)),
            _ => None,
        }
    }

    fn shape(&self, agg: vir::AggId) -> Shape {
        let layout = &self.aggs[agg.0 as usize];
        let ty = |t: &vir::Ty| match t {
            vir::Ty::Agg(a) => {
                let l = &self.aggs[a.0 as usize];
                format!("{} size={} align={}", l.name, l.size, l.align)
            }
            t => format!("{t:?}"),
        };
        Shape {
            size: layout.size,
            align: layout.align,
            fields: layout.fields.iter().map(|(t, o)| (ty(t), *o)).collect(),
            inputs: vec![],
            result: None,
        }
    }

    fn state_shape(&self, info: &async_fn::AsyncInfo) -> Shape {
        Shape {
            inputs: info.inputs.clone(),
            result: Some(info.result),
            ..self.shape(info.state)
        }
    }

    /// Take out the answers lowering keeps about the functions `edited` decides, and about the
    /// whole program (module docs), so that lowering the edited files again answers anew. What
    /// callees store stays when each does the same by itself (`same_callees`).
    pub(super) fn forget_answers(
        &mut self,
        files: &Edited,
        literals: bool,
        same_callees: bool,
        (more, defs): (Vec<About>, usize),
    ) -> Asked {
        let hir = self.hir;
        let edited = |d: DefId| files.has(hir.program(between()), d);
        let quiet: Vec<_> = (self.quiet.iter())
            .filter(|((d, _), _)| edited(*d))
            .map(|(k, v)| (*k, *v))
            .collect();
        self.quiet.retain(|(d, _)| !edited(*d));
        let lazy_returns: Vec<_> = (self.started_returns.iter())
            .filter(|(d, _)| edited(**d))
            .map(|(d, started)| (*d, !*started))
            .collect();
        self.started_returns.retain(|d| !edited(*d));
        let lazy_hands = std::mem::take(&mut self.lazy_hands);
        let states: Vec<_> = (self.asyncs.iter())
            .filter(|((d, _), _)| edited(*d))
            .map(|(k, info)| (k.clone(), self.state_shape(info)))
            .collect();
        self.asyncs.retain(|(d, _), _| !edited(*d));
        let envs: Vec<_> = (self.lay.envs.iter())
            .filter(|((d, _), _)| edited(*d))
            .map(|(k, a)| (k.clone(), self.shape(*a)))
            .collect();
        self.lay.envs.retain(|(d, _), _| !edited(*d));
        let by_ref: FxHashSet<_> = (self.by_ref_params.iter())
            .filter(|(d, _)| edited(*d))
            .cloned()
            .collect();
        self.by_ref_params.retain(|(d, _)| !edited(*d));
        // Asked of a closure before it is made (keep_pretest.rs): not known yet, as in a cold build.
        self.closure_parents.retain(|d, _| !edited(*d));
        let cpu_checks = std::mem::take(&mut self.cpu_checks.known);
        let plain_returns = (self.plain_returns.iter())
            .map(|(d, plain)| (*d, *plain))
            .collect();
        self.plain_returns = Default::default();
        let callers_captures = std::mem::take(&mut self.callers_captures);
        let observers = self.observers();
        self.lay.value_wraps.retain(|(d, _), _| !edited(*d));
        self.lay.gen_tables.retain(|(d, _), _| !edited(*d));
        // Of the whole program's code but for the values of literals, which none reads: kept as
        // they are where only such values changed.
        let whole = (!literals).then(|| Whole {
            captured_types: self.captured_types.take(),
            key_orders: self.key_orders.take(),
            fn_writes: self.fn_writes_were.take(),
            defs,
            fields_named: self.fields_named.take(),
            reached: std::mem::take(&mut self.reached_were),
            field_writes: self.writes_were.take(),
            callee_stores: match same_callees {
                true => FxHashMap::default(),
                false => std::mem::take(&mut self.callee_stores),
            },
            refs: std::mem::take(&mut self.refs),
        });
        Asked {
            quiet,
            lazy_returns,
            lazy_hands,
            states,
            envs,
            by_ref,
            cpu_checks,
            plain_returns,
            callers_captures,
            observers,
            whole,
            files: files.clone(),
            more,
        }
    }

    /// The answers taken by [`Cx::forget_answers`] are what lowering answers now; why not.
    /// Gives the functions of other files to lower again for an answer they were built with alone.
    pub(super) fn same_answers(&mut self, asked: Asked) -> Result<Vec<vir::FuncId>, String> {
        let name = |cx: &Self, d: DefId| cx.fn_def(d).name.clone();
        // The last call of a function of std's can go with the edit, and the function with it: nothing
        // asks about it any more, and nobody can say what it is called.
        let hir = self.hir;
        let there = |d: DefId| !matches!(hir.def(d), hir::Def::Absent);
        for ((d, level), was) in asked.quiet.into_iter().filter(|((d, _), _)| there(*d)) {
            if self.quiet_as(d, level) != was {
                let name = name(self, d);
                return Err(format!("the edit changes whether `{name}` runs user code"));
            }
        }
        for (d, was) in asked.lazy_returns.into_iter().filter(|(d, _)| there(*d)) {
            if self.returns_lazy(d) != was {
                let name = name(self, d);
                return Err(format!(
                    "the edit changes whether `{name}` returns a promise unstarted"
                ));
            }
        }
        for (d, was) in asked.lazy_hands.into_iter().filter(|(d, _)| there(*d)) {
            if self.lazy_hands(d) != was {
                let name = name(self, d);
                return Err(format!(
                    "the edit changes which task runs the promise `{name}` returns"
                ));
            }
        }
        for (key, was) in asked.states.into_iter().filter(|(key, _)| there(key.0)) {
            let now = self.asyncs.get(&key).map(|info| self.state_shape(info));
            if now.as_ref() != Some(&was) {
                let name = name(self, key.0);
                return Err(format!("the edit changes the state of async `{name}`"));
            }
        }
        for (key, was) in asked.envs.into_iter().filter(|(key, _)| there(key.0)) {
            // An environment not built again belongs to a closure the edit removed.
            let now = self.lay.envs.get(&key).map(|a| self.shape(*a));
            if now.is_some_and(|now| now != was) {
                let name = name(self, key.0);
                return Err(format!("the edit changes the captures of `{name}`"));
            }
        }
        let now: FxHashSet<_> = (self.by_ref_params.iter())
            .filter(|(d, _)| asked.files.has(hir.program(between()), *d))
            .cloned()
            .collect();
        if now != asked.by_ref {
            return Err("the edit changes which closures take their params by pointer".into());
        }
        for (d, was) in asked.cpu_checks.into_iter().filter(|(d, _)| there(*d)) {
            if self.cpu_check(d) != was {
                let name = name(self, d);
                return Err(format!(
                    "the edit changes whether `{name}` is a known CPU check"
                ));
            }
        }
        for (d, was) in asked.plain_returns.into_iter().filter(|(d, _)| there(*d)) {
            if self.returns_plain_tuples(d) != was {
                let name = name(self, d);
                return Err(format!(
                    "the edit changes whether `{name}` only returns tuples it made"
                ));
            }
        }
        if self.no_await_steps && self.observers() > asked.observers {
            return Err("the edit makes `await` steps observable".into());
        }
        let mut changed = asked.more;
        let mut early = FxHashSet::default();
        for (d, was) in asked.callers_captures {
            let since = self.callers_captures.get(&d).cloned();
            // The glue of one that is gone stays as it was built, for when a save brings it back.
            let now = match there(d) {
                true => find_callers_captures(self, d),
                false => was.clone(),
            };
            if now != was {
                changed.push(About::Callers(d));
            }
            // Lowered again before the function that makes the closure was.
            if since.is_some_and(|since| since != now) {
                let readers = self.readers.get(&About::Callers(d)).into_iter().flatten();
                early.extend(readers.flatten().copied());
            }
            self.callers_captures.insert(d, now);
        }
        let mut again = match asked.whole {
            Some(was) => self.same_whole(was, &asked.files, changed)?,
            None => vec![],
        };
        if !early.is_empty() {
            again.retain(|f| !early.contains(f));
            again.extend(&early);
            again.sort_unstable();
            if let Some(built) = &mut self.built_log {
                built.retain(|f| !early.contains(f));
            }
        }
        Ok(again)
    }

    /// How many of the jobs that observe `await` steps (async_fn/await_order.rs) the program does:
    /// through the executor in Velt's hooks (sched.rs, #3081), or a `declare c` of one of std's
    /// externs.
    fn observers(&self) -> usize {
        (async_fn::await_order::OBSERVERS.iter())
            .filter(|s| self.extern_map.contains_key(**s) || self.sched_observers.contains(**s))
            .count()
    }

    /// The whole-program answers, computed again from the new program, are the old ones.
    /// Where what a function stores is another, who reads it is known: those functions, to build
    /// again (`Cx::readers`).
    fn same_whole(
        &mut self,
        was: Whole,
        files: &Edited,
        mut changed: Vec<About>,
    ) -> Result<Vec<vir::FuncId>, String> {
        let hir = self.hir;
        let differs = |what: &str| Err(format!("the edit changes {what}, which callers read"));
        let was_defs = was.defs;
        let mut refs = was.refs;
        refs.forget(|d| matches!(hir.def(d), velt_sema::hir::Def::Absent));
        if refs.differs(&self.refs) {
            return differs("whether a value refers to counted objects");
        }
        if let Some(was) = was.captured_types {
            let now = (self.captured_types.take())
                .unwrap_or_else(|| clone_ring::captured_types(hir, between()));
            let others = now != was;
            self.captured_types = Some(now);
            if others {
                changed.extend(self.other_rings(between()));
            }
        }
        if let Some(was) = was.key_orders {
            let now =
                (self.key_orders.take()).unwrap_or_else(|| key_order::key_orders(hir, between()));
            if now != was {
                return differs("the order a type's keys are listed in");
            }
            self.key_orders = Some(now);
        }
        if let (Some(was), Some(now)) = (was.fn_writes, &self.fn_writes) {
            let Some(others) = now.changed(&was, hir, was_defs) else {
                return differs("what the program stores");
            };
            changed.extend(others.into_iter().map(|(d, v)| About::Writes(d, v)));
        }
        for (callee, was) in was.callee_stores {
            let now = self.find_summary_of(replaceable::CalleeId::of(callee));
            if now.as_deref() != was.as_deref() {
                changed.push(About::Stores(callee));
            }
        }
        if let (Some(was), Some(now)) = (was.fields_named, &self.assigned_fields) {
            let asked = self.readers.keys().copied();
            changed.extend(asked.filter(|about| match about {
                About::Assigned(d, i) => was.names((*d, *i)) != now.names((*d, *i)),
                _ => false,
            }));
        }
        if let Some(now) = &self.value_params {
            changed.extend(was.reached.iter().filter_map(|(about, was)| match about {
                About::Reaches(d, args) if now.of_args(*d, *args as usize) != *was => Some(*about),
                _ => None,
            }));
        }
        if let Some(was) = was.field_writes {
            let asked: Vec<About> = self.readers.keys().copied().collect();
            let now = self.field_writes.replace(was);
            let before: Vec<_> = asked.iter().map(|a| self.writes_answer(*a)).collect();
            self.field_writes = now;
            for (about, was) in asked.into_iter().zip(before) {
                if self.writes_answer(about) != was {
                    changed.push(about);
                }
            }
        }
        let bodies = self.readers.keys().filter(|about| match about {
            About::Body(d) => files.has(hir.program(between()), *d),
            _ => false,
        });
        changed.extend(bodies);
        let mut readers = FxHashSet::default();
        for about in changed {
            for reader in self.readers.get(&about).into_iter().flatten() {
                let Some(f) = reader else {
                    let d = match about {
                        About::Stores(callee) => self.callees[callee as usize].0,
                        About::Writes(d, _) | About::Body(d) | About::Callers(d) => d,
                        // Asked apart (kept.rs `trace_again`).
                        About::Traced(_) | About::Unique(_) => continue,
                        About::Reaches(..) => {
                            return differs("which params may reach a function value");
                        }
                        About::Tags | About::Sources(_) => {
                            return differs("what objects with keys their type lacks are made of");
                        }
                        About::ProxyTraced => return differs("what a `Proxy` may be of"),
                        About::Held(_) => return differs("what is held as `any`"),
                        About::Rings(_) => return differs("what closures capture"),
                        About::Views(_) => return differs("which objects are viewed as a type"),
                        About::Impls(_) => return differs("which types implement an interface"),
                        About::Assigned(..) | About::Written(..) | About::LooseWrites(..) => {
                            return differs("which fields code writes");
                        }
                    };
                    return match self.hir.def(d) {
                        hir::Def::Fn(f) => differs(&format!("what `{}` stores", f.name)),
                        _ => differs("what a function stores that is gone"),
                    };
                };
                readers.insert(*f);
            }
        }
        // Those built since read the new answers.
        let built: FxHashSet<_> = self.built_log.iter().flatten().copied().collect();
        let mut again: Vec<_> = readers.difference(&built).copied().collect();
        again.sort_unstable();
        Ok(again)
    }
}
