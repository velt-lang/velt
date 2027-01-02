//! The program-level lowering state (`Cx`), shared by every function's lowering
//! (`FnLower::cx`); its methods are in the modules of the concerns they serve.

use super::kept::grown::Grown;
use super::*;

/// Program-level lowering state.
pub(super) struct Cx<'h> {
    pub(super) hir: Whole<'h>,
    /// Which functions and function types throw (can_throw/), once asked, and the instances asked.
    pub(super) can_throw: Option<std::rc::Rc<super::can_throw::CanThrow>>,
    /// How often that was solved.
    pub(super) throws_solved: usize,
    /// The functions that throw nothing whatever else the program has (can_throw/calm.rs), once asked
    /// (`None` in it: none are known), and in a debug compiler what they are checked by.
    pub(super) calm: Option<Option<Box<super::can_throw::Calm>>>,
    pub(super) calm_checked: Option<std::rc::Rc<super::can_throw::CanThrow>>,
    /// The function last asked about that isn't calm: whom the program is solved for.
    pub(super) solved_for: Option<DefId>,
    /// The functions lowering found an error to leave that the answers said throw nothing, and
    /// those of the passes before, which the answers count (`FnLower::own_error`).
    pub(super) missed: std::collections::BTreeSet<DefId>,
    /// What a proxy may stand in for in this pass, by which `can_throw` is found.
    pub(super) standing: super::can_throw::Standing,
    pub(super) counted_missed: std::collections::BTreeSet<DefId>,
    pub(super) answered_shapes: super::can_throw::AnsweredShapes,
    /// The numbers of the definitions that share a name (boxing/seed/names.rs).
    pub(super) name_numbers: std::cell::OnceCell<super::boxing::Names>,
    pub(super) instances_throw: FxHashMap<(DefId, Vec<TyId>), bool>,
    /// What was said of the functions of std that no live code calls any more, in a kept lowering
    /// (`Cx::reached`).
    pub(super) throws_left: FxHashMap<DefId, super::can_throw::OfOne>,
    /// The prelude's `Proxy` class type, once looked up (proxy_throws.rs).
    pub(super) prelude_proxy: Option<Option<TyId>>,
    /// The prelude's `Proxy.__view` (any_view.rs), once looked up.
    pub(super) view_fn: Option<Option<DefId>>,
    /// `Cx::nothing_carrier`, once asked.
    pub(super) nothing_carrier: Option<Option<TyId>>,
    /// The conversion function per function type (any_generic_fn.rs), once looked up.
    pub(super) fn_views: Option<rustc_hash::FxHashMap<(TyId, bool), DefId>>,
    /// The fields a view looks at as it is made (any_view/walk.rs), once looked up.
    pub(super) walked: Option<super::any_view::walk::WalkedFields>,
    /// The save at hand counted types more (kept_askers.rs).
    pub(super) counts_more: bool,
    /// How many types there were before the save at hand, in a program that is kept: those after came with it.
    pub(super) known_types: usize,
    /// The order of the types that objects with extra keys are made of (extra_order.rs).
    pub(super) extra_order: super::extra_order::ExtraOrder,
    /// The roots of the class hierarchies whose dispose hooks may keep `this`
    /// (`type_kinds::keeping_roots`), found on first use.
    pub(super) keeps_roots: std::cell::OnceCell<rustc_hash::FxHashSet<velt_sema::hir::DefId>>,
    /// The types of the pairs whose parts convert where they are read (lazy_parts.rs).
    pub(super) lazy_tuples: std::cell::OnceCell<rustc_hash::FxHashSet<velt_sema::hir::TyId>>,
    /// Each class hierarchy's `Disposed`-table link slot (`Cx::disposed_link_slot`), by root;
    /// none for one with a generic class. Found in one pass on first use.
    pub(super) link_slots: std::cell::OnceCell<FxHashMap<DefId, Option<i128>>>,
    /// The standard library's functions by qualified name, built on the first lookup of the
    /// JSON glue (json/reader.rs `json_std_fn`): one map, not a scan of every def per call.
    pub(super) std_fns: std::cell::OnceCell<FxHashMap<&'h str, DefId>>,
    /// The first function or class of each name, and its module, built on first use
    /// (std_defs.rs): one map, not a scan of every def per call (7% of a build's lowering).
    pub(super) prelude_defs: std::cell::OnceCell<std_defs::StdDefs>,
    /// The class roots of the targets of `weak` fields, built on first use (weak_fields.rs
    /// `slot_target`).
    pub(super) weak_targets: std::cell::OnceCell<FxHashSet<DefId>>,
    /// Which types' values refer to counted objects, as the trace glue asks (boxing/refs.rs).
    pub(super) refs: boxing::refs::RefsMemo,
    /// The classes declaring a `[Symbol.toPrimitive]` method, built on first use (`%s` of one,
    /// console_format.rs `own_to_primitive`).
    pub(super) to_primitive_classes: std::cell::OnceCell<FxHashSet<DefId>>,
    /// The generic unions a method called through `any` by name returns, built on first use
    /// (any_generator.rs `generic_union_boxed`).
    pub(super) any_call_unions: std::cell::OnceCell<FxHashSet<DefId>>,
    /// Does a closure of the program capture what may lead to a promise (spawn_reach.rs
    /// `captures_promise`)? Once asked.
    pub(super) promise_captured: Option<bool>,
    /// Does a function of the program take kept `never` arguments (never_args.rs)?
    pub(super) never_taken: std::cell::OnceCell<bool>,
    /// Report each use of a captured variable's cell to the debug runtime (`cell_checks`).
    pub(super) cell_checks: bool,
    /// A `with` knows which `Mutex`es its thread holds (`LowerOptions::lock_checks`).
    pub(super) lock_checks: bool,
    /// The build may link the executor's prebuilt object (`LowerOptions::executor_object`, and
    /// every WebAssembly build).
    pub(super) executor_object: bool,
    /// Lower the entries of std's prebuilt object (`LowerOptions::entries`).
    pub(super) entries: bool,
    /// Lower std's allocator hooks with the first allocator call of each kind (`heap_hooks`).
    pub(super) heap_hooks: bool,
    /// End `velt_main` and every exit with the checking allocator's report (`heap_checks`).
    pub(super) heap_checks: bool,
    /// The program is a library (`LowerOptions::library`).
    pub(super) library: bool,
    /// The target triple, for C and host functions (`LowerOptions::target`).
    pub(super) target: String,
    /// CPU checks known while lowering (cpu_checks.rs).
    pub(super) cpu_checks: cpu_checks::CpuChecks,
    /// What the program was asked for and lacks (not_there.rs).
    pub(super) not_there: super::std_defs::not_there::NotThere,
    /// The pools' sizes the manifests set, by C library (`LowerOptions::native_threads`).
    pub(super) native_threads: Vec<(String, usize)>,
    /// The compiled patterns (`LowerOptions::regex_images`).
    pub(super) regex_images: Option<String>,
    /// Calls of C and host functions the target lacks: (the declaration, the calling function, the
    /// user code being lowered then, `user_site`).
    pub(super) unavailable: Vec<(DefId, Option<DefId>, velt_common::Span)>,
    /// Deferred types an instantiation met that sema didn't reduce (`types.rs` `reduce_op`).
    pub(super) unreduced: Vec<TyId>,
    /// Closures whose last parameter is a rest parameter (`abi.rs` `rest_tuple_params`).
    pub(super) rest_closures: FxHashSet<DefId>,
    /// Errors only an instantiation shows: a spread of a generic value into a rest it can't
    /// serve (array/spread_param.rs), a cast to a type with a member the value's type lacks
    /// (any_cast_lacks.rs).
    pub(super) instance_errors: Vec<velt_common::Diagnostic>,
    /// C functions called with a signature their symbol already has another one of (c_call.rs).
    pub(super) c_clashes: Vec<velt_common::Diagnostic>,
    /// The symbols C functions declared (c_call.rs): a later extern of the same symbol with
    /// another signature is that clash, reported, not an internal error.
    pub(super) c_symbols: FxHashMap<String, c_call::CDecl>,
    /// The statics of C variables (c_global.rs), by link symbol.
    pub(super) c_globals: FxHashMap<String, StaticId>,
    /// `LowerOptions::jit`: C variables by their own symbols (c_global.rs).
    pub(super) jit: bool,
    /// Of each lowered function that has some, the params it keeps and is lent (param_attrs/lent.rs).
    pub(super) lent_params: FxHashMap<DefId, u64>,
    /// The arguments of the call being lowered that the callee keeps and is lent.
    pub(super) lent_args: u64,
    /// The C declarations whose signature clash is reported (once each).
    pub(super) c_clashes_reported: rustc_hash::FxHashSet<DefId>,
    /// velt/ffi's hooks found so far (c_call.rs): each is looked up once per program.
    pub(super) ffi_hooks: FxHashMap<&'static str, DefId>,
    /// Per user call site of a standard-library function, that function (call.rs): what an
    /// unavailable C function deep in std is reported as, at the user's call.
    pub(super) std_calls: FxHashMap<velt_common::Span, DefId>,
    /// The 16-byte slot a `struct` returned in a register passes through (abi.rs `RegRet`).
    pub(super) reg_slot_agg: Option<vir::AggId>,
    /// Lower no `await` steps (async_fn/await_order.rs): the program was lowered once and
    /// nothing in it can make a task's await word non-0.
    pub(super) no_await_steps: bool,
    /// Lower no `await` steps in the entry's poll function (await_order.rs `entry_takes_no_steps`):
    /// only an inline `Promise.all` can raise the word, and the entry is only ever its task's root.
    pub(super) entry_no_steps: bool,
    /// This pass only finds the counted types (`lower_program`): functions leave out the work
    /// that finds none, the versions of their view loops (view_unswitch/mod.rs).
    pub(super) facts_only: bool,
    /// The pass may leave out what only the program needs once it can't be the last
    /// ([`Cx::sketches`]).
    pub(super) may_sketch: bool,
    /// The pass started from what other programs count (boxing/seed/starter.rs).
    pub(super) borrowed_start: bool,
    /// The functions built as their calls alone since then (`VELT_LOWER_PROFILE`).
    pub(super) sketched: usize,
    /// Who got an answer in this pass that turned since (late_answers.rs).
    pub(super) late: super::late_answers::Late,
    /// The pass works the cycle-capable set out (boxing/cycles.rs). The facts the
    /// analysis reads (closure environments by key, interface tables, generator states)
    /// are recorded in every pass (`Boxing::cycles`).
    pub(super) cycle_facts: bool,
    /// Record where the values of each type are made (boxing/cycles_sites.rs): the cycle report of
    /// `VELT_DEBUG_COUNTED` or the `perf/cycle-capable` lint is asked for.
    pub(super) report_sites: bool,
    /// The program has loaded the prelude's `Proxy`: it may make proxies.
    pub(super) proxy_loaded: bool,
    /// The functions of this facts-only pass whose view loops are left to version once the
    /// counted types are complete, and those of the functions being built (deferred_versions.rs).
    pub(super) deferred: FxHashMap<FuncId, deferred_versions::Deferred>,
    pub(super) deferred_new: Vec<deferred_versions::Deferred>,
    /// The functions whose view loops this pass versioned (`VELT_LOWER_PROFILE`).
    pub(super) versioned: usize,
    /// Copy of the HIR type table, extended with substituted (monomorphic) types.
    pub(super) types: TyTable,
    pub(super) aggs: Grown<AggLayout>,
    pub(super) externs: Vec<ExternFn>,
    pub(super) extern_map: FxHashMap<String, ExternId>,
    /// The externs of variadic C calls passing a struct, one per call shape (`Cx::c_call_shape`).
    pub(super) c_shapes: Vec<ExternId>,
    /// The tuple types the function being built writes in place, and those of its `Copy`
    /// parameters it only reads (boxing/tuples.rs).
    pub(super) cur_tuple_writes: Vec<TyId>,
    pub(super) cur_read_params: Vec<TyId>,
    pub(super) statics: Grown<StaticData>,
    /// The module state's descriptor, once a slot is used (module_state.rs).
    pub(super) module_desc: Option<StaticId>,
    /// The module state slots some code assigns as a whole, once asked (module_state.rs).
    pub(super) reassigned_slots: Option<module_state::Reassigned>,
    /// The arrows module state's initializers make once (module_state/fixed.rs), once asked.
    pub(super) once_made: Option<rustc_hash::FxHashSet<hir::DefId>>,
    /// The module state slots that may hold a function that lasts (module_state/lasting.rs), once asked.
    pub(super) may_last: Option<module_state::MayLast>,
    /// Whether a constant asks which lists are written, and what each definition writes
    /// (boxing/lists.rs).
    pub(super) lists_asked: Option<bool>,
    pub(super) list_writes_of: super::boxing::ListWrites,
    /// The constants that are only used in place (module_state/used_in_place.rs), once asked.
    pub(super) used_in_place: Option<module_state::UsedInPlace>,
    /// The fields of object types some code assigns, once asked (index_order.rs).
    pub(super) assigned_fields: Option<index_order::AssignedFields>,
    /// What they were, where a reload's are others (kept_answers.rs).
    pub(super) fields_named: Option<index_order::Named>,
    pub(super) fn_writes_were: Option<write_effects::FnWrites>,
    /// The answers of `value_params` functions were built with, in the program before.
    pub(super) reached_were: Vec<(super::kept::About, u64)>,
    pub(super) writes_were: Option<std::rc::Rc<replaceable::FieldWrites>>,
    /// The types of what the program's own closures captured, once asked (clone_ring.rs).
    pub(super) captured_types: Option<FxHashSet<TyId>>,
    /// What was said of the types asked about by them, in a program that is kept (`Cx::clone_rings`).
    pub(super) rings: FxHashMap<TyId, bool>,
    /// The types whose keys are listed in another order than declared, once asked (key_order.rs).
    pub(super) key_orders: Option<key_order::KeyOrders>,
    /// What each function may store, with what it calls, once asked (write_effects.rs).
    pub(super) fn_writes: Option<write_effects::FnWrites>,
    /// The prelude's `Error` class, once looked up (js_string.rs).
    pub(super) prelude_error: Option<Option<hir::DefId>>,
    /// The prelude's `TypeError` class, once looked up (any_not_fn.rs).
    pub(super) prelude_type_error: Option<Option<hir::DefId>>,
    /// The prelude's top-level `await` mark (async_fn/suspend.rs).
    pub(super) tla_mark: Option<Option<hir::DefId>>,
    pub(super) static_map: FxHashMap<(Vec<u8>, u32), StaticId>,
    /// The unions a value may be `undefined` in, once asked for (undefined_union.rs).
    pub(super) undefined_unions: Option<std::rc::Rc<super::undefined_union::UndefinedUnions>>,
    /// Each module constant table's stored elements (`table_read`): data and length, else `None`.
    pub(super) tables: FxHashMap<hir::DefId, Option<(StaticId, usize)>>,
    /// Each static atomic's data so far, `None` for a global that is not one (static_atomic.rs).
    pub(super) static_atomics: FxHashMap<hir::DefId, Option<StaticId>>,
    /// Each module-level `let`'s slot in the module state (its position in `ModuleState::slots`).
    pub(super) slot_index: FxHashMap<hir::DefId, u32>,
    pub(super) fut_header: Option<crate::vir::AggId>, // a heap future's header (raw_memory.rs `fut_header`)
    pub(super) sched_tasks: bool, // the executor in Velt's hooks start promises or spawn tasks (sched.rs)
    pub(super) sched_used: bool, // a task or timer hook of the executor in Velt is called (module_state.rs)
    /// The program installs values on the workers (velt/task `installOnWorkers`, #5224): module
    /// state goes through the isolates' hooks (module_state.rs `note_isolates`).
    pub(super) isolates: bool,
    /// The app's declared functions whose values the program takes (app_fn_values.rs
    /// `note_fn_value`), by the code of the value.
    pub(super) app_fn_values: std::collections::BTreeSet<u32>,
    /// The definition whose build says so (std's `schedIsolateAsk`), once looked up.
    pub(super) isolate_mark: Option<Option<hir::DefId>>,
    /// The observers of `await` steps (await_order.rs `OBSERVERS`, by the runtime function each
    /// stands for) the program calls as the executor in Velt's hooks, and whether it takes the
    /// steps as its hook (`sched_await_tick`): sched.rs.
    pub(super) sched_observers: FxHashSet<&'static str>,
    pub(super) sched_steps: bool,
    /// Did sema declare module_blocks.velt's hooks in its object (sched.rs `module_hook_live`)?
    pub(super) module_hooks_declared: std::cell::OnceCell<bool>,
    /// The first `declare`d function of each symbol and name, built on first use (hook_calls.rs
    /// `hook_declared`): a scan per string copy and drop took 3% of a large debug build.
    pub(super) hook_externs: std::cell::OnceCell<FxHashMap<&'h str, DefId>>,
    pub(super) unread: super::module_state::Unread, // slots nothing reads
    pub(super) held: Option<Vec<(FuncId, Work)>>, // module state's accesses, until main is built (drain)
    /// The trace glue, built last of all (late_answers/traces.rs).
    pub(super) traces: super::late_answers::traces::Traces,
    pub(super) statics_table: Option<StaticId>, // the process statics' table, its release to fill in
    /// The cycle collector's descriptor of each cycle-capable class a release site needed
    /// (glue/cycle_desc.rs), and the table `main` registers them in, filled in last.
    pub(super) cycle_descs: FxHashMap<TyId, StaticId>,
    pub(super) cycle_cell_descs: FxHashMap<TyId, StaticId>, // and of the tracked cells, by value
    pub(super) cycle_table: Option<StaticId>,
    /// The class id number of each `struct` type with an interface table (class_test.rs
    /// `VALUE_IDS`), in the order the tables are made.
    pub(super) value_ids: FxHashMap<TyId, u64>,
    /// Slots are filled as the worklist is processed.
    pub(super) funcs: Vec<Option<Function>>,
    /// What is noted of those whose bodies are put away or handed over (noted.rs).
    pub(super) noted: FxHashMap<FuncId, super::noted::Noted>,
    /// `LowerOptions::packs_after`, and how many functions the pass has built.
    pub(super) packs_after: Option<usize>,
    pub(super) packed: usize,
    pub(super) work_map: FxHashMap<Work, FuncId>,
    pub(super) queue: VecDeque<(FuncId, Work)>,
    /// The glues that depend on the types `any` values hold (`AnyIface`, any_iface.rs, and
    /// `AnyNumeric`, any_number.rs), built last, each with the number of such types then.
    pub(super) iface_glues: Vec<(FuncId, Work, Option<usize>)>,
    /// The types held as `any` in order (held_types.rs).
    pub(super) held_types: super::held_types::HeldTypes,
    /// The glues `length` and `name` of function values go through (fn_shapes.rs).
    pub(super) fn_tables: Vec<(FuncId, Work)>,
    /// Params given `noalias` or `frozen`, with their types, for `unfreeze_module_reach`
    /// (boxing/module_reach.rs); those of the function being declared until it is built.
    pub(super) unique_params: Vec<(FuncId, u32, TyId)>,
    /// Those, and whether module state reached values of the type, for a save after which it has other slots
    /// (`Cx::reached_otherwise`).
    pub(super) was_unique: Vec<(FuncId, u32, TyId, bool)>,
    pub(super) declared_unique: Vec<(u32, TyId)>,
    /// Functions currently being built (eager builds of poll functions detect recursion).
    pub(super) building: FxHashSet<FuncId>,
    /// The functions built since it was set (kept.rs: what a splice lowered).
    pub(super) built_log: Option<Vec<FuncId>>,
    /// Layout facts of every async function instance whose poll function has been built.
    pub(super) asyncs: FxHashMap<(DefId, Vec<TyId>), async_fn::AsyncInfo>,
    /// Closure instances whose declared scalar params are passed by pointer: `Mutex.with`
    /// callbacks update the locked value in place.
    pub(super) by_ref_params: FxHashSet<(DefId, Vec<TyId>)>,
    pub(super) lay: layout::Layouts,
    /// Class tables and the glue slots code dispatches (glue/slot_uses.rs).
    pub(super) glue_slots: glue::GlueSlots,
    /// Line tables when lowering with a source map (`lower_with`).
    pub(super) locs: Option<std::rc::Rc<srcloc::LocMap>>,
    /// Debug types of source variables (`LowerOptions::debug_info`, debug_vars.rs).
    pub(super) debug: Option<debug_vars::DebugTypes>,
    /// `LowerOptions::debug_std`.
    pub(super) debug_std: bool,
    /// The functions whose calls don't report their call site (`tracks_caller`).
    pub(super) untracked: cyclic::Cyclic<DefId>,
    /// HIR nodes of the standard-library functions `tracks_caller` scanned (track_caller.rs).
    pub(super) tracked_size: FxHashMap<DefId, usize>,
    /// The families of classes asked whether their objects stay as they were made, by their roots
    /// (module_state/lasting_class.rs).
    pub(super) clean_classes: FxHashMap<DefId, bool>,
    /// A value asked whether it may last holds an object (module_state/lasting_deep.rs).
    pub(super) deep_met: bool,
    /// The words of the walks that mark objects: the slots', and those of all (the same).
    pub(super) lasting_words: FxHashMap<u32, crate::vir::StaticId>,
    /// The families whose objects module constants nothing assigns may hold (module_state/lasting_class.rs).
    pub(super) constant_classes: Option<std::rc::Rc<rustc_hash::FxHashSet<DefId>>>,
    /// The types of the lists and counted objects in them that may last (the same).
    pub(super) constant_values: rustc_hash::FxHashSet<TyId>,
    /// Those being asked whether they may (the same).
    pub(super) values_asked: Vec<TyId>,
    /// Memoized `keeps_param` answers (kept_params.rs).
    pub(super) kept_params: FxHashMap<(DefId, u32), bool>,
    /// Memoized `quiet` answers, per level (quiet.rs).
    pub(super) quiet: cyclic::Cyclic<(DefId, quiet::Quiet)>,
    /// The functions that return no promise unstarted (`returns_lazy`, async_fn/lazy_return.rs).
    pub(super) started_returns: cyclic::Cyclic<DefId>,
    /// Memoized `lazy_hands` answers (async_fn/hand.rs).
    pub(super) lazy_hands: FxHashMap<DefId, u32>,
    /// The fields written after their object was made, once asked (replaceable.rs).
    pub(super) field_writes: Option<std::rc::Rc<replaceable::FieldWrites>>,
    /// The params that may reach a function value, once asked: the HIR doesn't change between
    /// passes, so a pass hands them on.
    pub(super) value_params: Option<std::rc::Rc<velt_sema::value_params::ValueParams>>,
    /// Whether dropping a value of each type can run a `dispose` (replaceable.rs).
    pub(super) dispose_types: FxHashMap<TyId, bool>,
    /// The function values whose body is known (known_calls.rs), once asked for.
    pub(super) known_calls: Option<std::rc::Rc<super::known_calls::KnownCalls>>,
    /// What each direct callee does by itself, which `callee_stores` is made of.
    pub(super) callee_nodes: FxHashMap<u32, Option<super::callee_stores::Node>>,
    /// What direct callees write, once asked (callee_stores.rs).
    pub(super) callee_stores: FxHashMap<u32, Option<std::rc::Rc<super::callee_stores::Stores>>>,
    /// The functions built with each answer about what a function writes; `None` stands for a
    /// question outside of any (kept_answers.rs `Cx::note_reader`).
    pub(super) readers: FxHashMap<kept::About, FxHashSet<Option<FuncId>>>,
    /// Whether each tuple a function returns is one it just made, once asked (plain_tuples.rs).
    pub(super) plain_returns: cyclic::Cyclic<DefId>,
    /// Whether a function returns nothing but tuple literals, once asked (apart_returns.rs).
    pub(super) literal_returns: FxHashMap<DefId, bool>,
    /// Direct callees asked about, by `replaceable::CalleeId`.
    pub(super) callees: Vec<(DefId, Vec<TyId>)>,
    /// Their ids, by definition and type arguments.
    pub(super) callee_ids: FxHashMap<DefId, Vec<(Vec<TyId>, replaceable::CalleeId)>>,
    /// Interned static `VeltStr` objects (`static_str_object`).
    pub(super) str_objects: FxHashMap<String, StaticId>,
    /// The static shapes of record literals, by their keys (record_shaped.rs).
    pub(super) shapes_made: FxHashMap<Vec<String>, StaticId>,
    /// The descriptors of closures a transfer watches, by content (glue/closure_left.rs).
    pub(super) watch_descs: FxHashMap<super::glue::closure_left::DescKey, StaticId>,
    /// A key is searched in a table of names, not compared with each (key_rows.rs): debug builds.
    pub(super) finds_keys_in_tables: bool,
    /// The tables of names a key is searched in, by their rows (key_rows.rs).
    pub(super) key_tables: FxHashMap<Vec<(String, u32)>, StaticId>,
    /// The tables of the messages of failed conversions, by their texts (any_errors.rs).
    pub(super) text_tables: FxHashMap<Vec<String>, StaticId>,
    /// The words of static string boxes, by the literal (str_box.rs).
    pub(super) str_box_words: FxHashMap<String, StaticId>,
    /// The records of the compiler's symbols (`Intrinsic::SymbolStatic`, symbols.rs).
    pub(super) symbol_records: symbols::SymbolRecords,
    /// Types whose values carry a reference count in this pass (boxing/).
    pub(super) boxing: boxing::Boxing,
    /// What [`Cx::number_of`] numbered so far.
    pub(super) numbered: rustc_hash::FxHashMap<(program::Numbered, u32), u32>,
    /// Sharing facts observed in this pass (boxing/).
    pub(super) facts: boxing::Facts,
    /// Set while a `Callee::Dyn` call looks up its entry in a generic slot's instantiation table
    /// (glue/generic_slots.rs): the only way a list of type arguments enters one.
    pub(super) dyn_call_lookup: bool,
    /// Generic instances shared by shape in this pass (shape/).
    pub(super) shapes: shape::Shapes,
    /// `Program::impls` indexes per interface (`impls_of`), built on first use.
    pub(super) iface_impls: Option<FxHashMap<DefId, Rc<[u32]>>>,
    /// Those by the type they are for (impl_index.rs).
    pub(super) impl_indexes: FxHashMap<DefId, Rc<super::impl_index::ImplIndex>>,
    /// Finished `extend` lookups by `(interface, arguments, type)` (impl_lookup.rs), and bound
    /// checks through blocks (ext_exists.rs).
    pub(super) ext_memo: FxHashMap<impl_lookup::MemoKey, Option<impl_lookup::Fit>>,
    pub(super) exists_memo: FxHashMap<ext_exists::ExistsKey, bool>,
    /// Classes with a `clone()` of their own, and that method (`own_clone`, transfer.rs),
    /// found on first use.
    pub(super) own_clones: Option<FxHashMap<DefId, DefId>>,
    /// Memoized `own_clone` answers per class type (only resource owners' are honoured).
    pub(super) honoured_clones: FxHashMap<TyId, Option<DefId>>,
    /// Has the program a `[Symbol.dispose]` whose code may look at a container of its own
    /// (`drop_may_dispose`, disposes.rs), found on first use.
    pub(super) program_disposes: Option<bool>,
    /// Does a closure of the program capture a value whose end it may see (end_seen.rs)?
    pub(super) captured_ends: Option<bool>,
    /// The tags one error union's members have in another, where only these differ (widen.rs).
    pub(super) new_tags: FxHashMap<(TyId, TyId), Option<Rc<[u32]>>>,
    /// Memoized `reaches_dispose` answers per type (disposes.rs).
    pub(super) reaches_dispose_memo: FxHashMap<TyId, bool>,
    /// Memoized `reaches_fn` and `walk_reenters` answers per type (transfer.rs): each walk glue
    /// of a type asks them again.
    pub(super) reaches_fn_memo: FxHashMap<TyId, bool>,
    pub(super) reenters_memo: FxHashMap<TyId, bool>,
    /// Memoized `fn_replaceable_in` answers per type (param_attrs.rs).
    pub(super) fn_replaceable_memo: FxHashMap<TyId, bool>,
    /// Memoized `dyn_modes` per (interface, slot).
    pub(super) dyn_modes_memo: FxHashMap<(DefId, u32), Option<Vec<hir::PassMode>>>,
    /// `holds_mutex` by type, depth and `atomic` (param_attrs.rs): a wide type repeats parts.
    pub(super) mutex_memo: FxHashMap<(TyId, u32, bool), bool>,
    /// One type per anonymous object shape (types.rs `canon`).
    pub(super) anon: types::AnonShapes,
    /// What of it was kept while something is asked (types/asking.rs).
    pub(super) asked: types::asking::Asked,
    /// The value types whose promises all reject with `any` (promise_payloads.rs).
    pub(super) rejecting: super::promise_payloads::Rejecting,
    /// What things are called when functions ask about them, once asked for (names.rs).
    pub(super) names: std::cell::OnceCell<names::Names<'h>>,
    /// The types spelled for symbols (type_spelling.rs).
    pub(super) spellings: super::type_spelling::Spellings,
    /// `hir::Program::generated` by work items' canonical type arguments (made on first use).
    pub(super) generated_canon: Option<super::generated_bodies::Generated>,
    /// The function whose instance is being built (for `nothing_clashes`).
    pub(super) cur_def: Option<DefId>,
    /// The function being built.
    pub(super) cur_func: Option<FuncId>,
    /// The read mode of the function being built (`Work::Checked`, `Work::Read`).
    pub(super) cur_mode: LkMode,
    /// Whether the function being built is a `Work::ReadOwn`, and one in a `Work::Deferred`.
    pub(super) cur_own: bool,
    pub(super) cur_own_deep: bool,
    /// For a `Work::ByMode` being built: the instance its entry calls in read mode.
    pub(super) by_mode_target: Option<FuncId>,
    /// The functions that ask the thread's read mode (`Work::Checked`) and may run
    /// the program's code: a generator's body, a dispose (boxing/reads_built.rs).
    pub(super) asks_mode: FxHashSet<FuncId>,
    /// Each closure literal's function, and whether it is a `read` callback in read mode.
    pub(super) closure_parents: FxHashMap<DefId, (Option<DefId>, bool)>,
    /// What `glue::callers_captures` said of each closure it was asked about.
    pub(super) callers_captures: FxHashMap<DefId, Vec<u32>>,
    /// Functions whose instances made an option of an option with another nothing (`T | null`
    /// at `T = U | undefined`, or the reverse; types.rs `intern`), which this phase cannot
    /// represent (issue #930): reported, not lowered silently.
    pub(super) nothing_clashes: Vec<Option<DefId>>,
    /// The layouts too large for a value (too_large.rs).
    pub(super) too_large: Vec<super::too_large::TooLarge>,
    /// Deep copies of frozen values holding an `Atomic` (atomic.rs `note_frozen_copy`).
    pub(super) atomic_copies: Vec<velt_common::Span>,
    /// The user code being lowered (atomic.rs `user_span`), for errors found in a standard
    /// library instance: the innermost expression of a user file, or else the user code that
    /// first requested the function being built.
    pub(super) user_site: velt_common::Span,
    /// Per function, the `user_site` that first requested it.
    pub(super) fn_sites: rustc_hash::FxHashMap<FuncId, velt_common::Span>,
    /// What instantiations show for the casts in generic code (any_cast_lacks.rs).
    pub(super) inst: any_cast_lacks::InstanceFacts,
    /// The first `user_site` that shared each type, or borrowed it through a container
    /// (boxing `note_share`, `note_projection`): where a counted `Atomic` is reported.
    pub(super) share_sites: rustc_hash::FxHashMap<TyId, velt_common::Span>,
    /// The locks the program shares by value (`counted_lock_diagnostics`).
    pub(super) shared_locks: rustc_hash::FxHashSet<TyId>,
    /// The shared type each type `close_boxing` reached through shared values came from.
    pub(super) share_from: rustc_hash::FxHashMap<TyId, TyId>,
    /// Non-zero while a prelude `Map`'s field types are substituted (`keeps_nothings_apart`).
    pub(super) map_fields: u32,
    /// Whether calls get cleanup pads, and the last poll function's pad links (cleanup.rs).
    pub(super) unwinding: cleanup::Unwinding,
    /// The functions in values and tables, with the forms of their callers (stored_forms.rs).
    pub(super) forms: stored_forms::Forms,
}
