//! HIR → VIR lowering. See the crate docs (lib.rs) for the ABI and layout conventions.
//!
//! - [`Cx`] (program.rs) holds program-level state: the monomorphic type table (types.rs),
//!   aggregate layouts (layout.rs), extern/static interning (vtables are relocated static tables,
//!   glue/vtable.rs) and the worklist of functions to build, keyed by [`Work`] (instances by
//!   `(DefId, type args)`, per-type glue, borrow-ABI thunks, async poll/drop functions, helpers).
//! - [`FnLower`] builds one VIR function. For user functions abi.rs sets up params/locals and
//!   stmt.rs, expr.rs, place.rs, call.rs, … lower the body; glue/ builds compiler-generated
//!   functions with the same CFG primitives (cfg.rs). A stack of [`Scope`]s owns drop
//!   obligations, loop targets, `try` handlers and `finally` blocks, so every exit edge emits
//!   exactly the cleanup it needs (drops.rs, errors.rs).
//! - Drop elaboration: a droppable local whose ownership changes inside a conditional region gets
//!   a Bool drop flag (flags.rs); all others are tracked statically during lowering.
//! - Async functions (M3) become poll/drop state machines (async_fn/); JSON glue lives in json/.
//! - Source locations (srcloc.rs): with a source map every statement records its HIR node's
//!   location, and panics name theirs (track_caller.rs for std helpers such as `unwrap`).

mod abi;
mod adapters;
mod address_thunk;
mod adt;
mod any;
mod any_added_props;
mod any_args;
mod any_array_proto;
mod any_await;
mod any_borrowed;
mod any_builtin;
mod any_cast_lacks;
mod any_checks;
mod any_delete;
mod any_enum;
mod any_eq;
mod any_errors;
mod any_exact;
mod any_fn_props;
mod any_generator;
mod any_generic_fn;
mod any_get_builtin;
mod any_glue;
mod any_has;
mod any_has_builtin;
mod any_iface;
mod any_index_match;
mod any_keys;
mod any_member;
mod any_not_fn;
mod any_number;
mod any_object_fill;
mod any_own;
mod any_promise_cast;
mod any_proxy;
mod any_ready;
mod any_record;
mod any_reflect;
mod any_rest;
mod any_set;
mod any_set_site;
mod any_threw;
mod any_to_record;
mod any_try_set;
mod any_tuple;
mod any_unbox_slow;
mod any_view;
mod append;
mod array;
mod array_view;
mod array_view_index;
mod array_view_ops;
mod assign_target;
mod async_context;
mod async_fn;
mod atomic;
mod atomic_ref;
mod atomic_str;
mod attempt;
mod bigint_eq;
mod bits;
mod boxes;
mod boxing;
mod fault_variants;
mod field_absent;
mod frozen_mark;
mod kept;
mod passes;
pub use boxing::CountedSeed;
pub use kept::{Delta, KeptLowering, Refused};
use passes::lower_program_kept;
pub(crate) use passes::{lower_program, lower_program_cycle_sites, lower_program_seeded};
mod c_call;
mod c_callback;
mod c_export;
mod c_export_struct;
pub(crate) mod c_global;
mod c_handles;
mod c_layout;
mod c_pointer_checks;
mod c_struct_call;
mod c_struct_wasm;
mod c_thunk;
mod call;
mod consts;
use consts::{cfunc, cint, ice, unit};
mod callee;
mod caller_aliases;
mod caller_stores;
mod callers_own;
mod cell_fields;
mod cells;
mod cfg;
mod class_ids;
mod class_test;
mod cleanup;
mod closure;
mod console;
mod console_format;
mod cpu_checks;
mod ctor_init;
mod debug_vars;
mod decorators;
mod deferred_versions;
mod dispatch;
mod drops;
mod entry;
mod entry_foreign;
mod epoch_sections;
mod error_message;
mod errors;
mod expr;
mod ext_exists;
mod flags;
mod for_of;
mod for_of_shared;
mod foreign;
mod frame_envs;
mod keep_pretest;
mod lent_variant;
mod lower_profile;
mod moved_args;
mod never_operand;
mod ptr_memory;
mod raw_memory;
mod sched;
mod slot;
mod state;
use state::{DropEntry, LInfo, LState, Scope, ScopeKind};
mod arg_moves;
mod compound_assign;
mod extern_args;
mod fn_rest_tuple;
mod fn_shapes;
mod fresh_fns;
mod frozen;
mod glue;
mod half;
mod hand_result;
pub(crate) mod hook_calls;
mod hooks;
mod host;
mod impl_lookup;
mod index_order;
mod intrinsics;
mod job;
mod js_string;
mod json;
mod key_any;
mod key_order;
mod key_order_names;
mod key_order_word;
mod keys;
mod kinds;
mod layout;
mod leave_levels;
mod literal_accessors;
mod literal_method;
mod literal_moves;
mod match_switch;
mod matching;
mod module_lock;
mod module_state;
mod narrowed_paths;
mod operand;
mod ops;
mod option_text;
mod param_any;
mod param_attrs;
mod pattern;
mod place;
mod program;
mod proxy_apply;
mod proxy_call;
mod proxy_member_call;
mod proxy_method;
mod proxy_routed;
mod proxy_throws;
mod proxy_typed;
mod proxy_write;
mod quiet;
mod rc;
mod receiver;
mod record_view;
mod record_view_drop;
mod record_view_own;
mod reg_args;
mod replaceable;
mod rest_tuple_params;
mod ret_abi;
mod rt;
mod rw_calls;
mod same;
mod sequence;
mod shape;
mod share;
mod simd;
mod spread_object;
mod spread_update;
mod spread_word;
mod srcloc;
mod stabilize;
mod static_atomic;
mod std_defs;
mod stdout;
mod stmt;
mod str_data;
mod strbuf;
mod stringify;
mod strings;
mod symbols;
mod system_views;
mod tables;
mod takes_out;
mod template;
mod this_fn;
mod thread_local;
mod track_caller;
mod transfer;
mod transfer_map;
mod truthy;
mod tuple_rest_union;
mod tuple_view;
mod type_kinds;
#[cfg(test)]
pub(crate) use type_kinds::keeps_queries;
mod type_tests;
mod types;
mod undefined_array;
mod unset_reads;
mod upcast;
mod view_options;
mod view_table;
mod view_unswitch;
mod view_unswitch_addrs;
mod view_unswitch_handover;
mod view_unswitch_plain;
mod weak;
mod weak_captures;
mod weak_fields;
mod weak_globals;
mod weak_object;
mod weak_view;
mod widen;
mod work;
mod write_effects;

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use std::rc::Rc;

pub(super) use kinds::LkMode;
use kinds::ThunkKind;
use velt_sema::hir::{self, DefId, LocalId, TyId, TyTable};
use work::Work;

use crate::vir::{
    self, AggLayout, BlockId, ExternFn, ExternId, FuncId, Function, Local, LocalDecl, Operand,
    Place, SrcLoc, StaticData, StaticId, Terminator,
};
use crate::LowerOptions;

pub(crate) use cfg::successors;
pub(crate) use glue::Glue;
// The VIR interpreter (tests) formats like the runtime.
use glue::VtableKey;
#[cfg(test)]
pub(crate) use glue::{inspect_key, inspect_quote};
#[cfg(test)]
pub(crate) use lower_profile::PASSES;

/// Program-level lowering state.
struct Cx<'h> {
    hir: &'h hir::Program,
    /// The prelude's `Proxy` class type, once looked up (proxy_throws.rs).
    prelude_proxy: Option<Option<TyId>>,
    /// The prelude's `Proxy.__view` (any_view.rs), once looked up.
    view_fn: Option<Option<DefId>>,
    /// The roots of the class hierarchies whose dispose hooks may keep `this`
    /// (`type_kinds::keeping_roots`), found on first use.
    keeps_roots: std::cell::OnceCell<rustc_hash::FxHashSet<velt_sema::hir::DefId>>,
    /// Each class hierarchy's `Disposed`-table link slot (`Cx::disposed_link_slot`), by root;
    /// none for one with a generic class. Found in one pass on first use.
    link_slots: std::cell::OnceCell<FxHashMap<DefId, Option<i128>>>,
    /// The standard library's functions by qualified name, built on the first lookup of the
    /// JSON glue (json/reader.rs `json_std_fn`): one map, not a scan of every def per call.
    std_fns: std::cell::OnceCell<FxHashMap<&'h str, DefId>>,
    /// The first function or class of each name, and its module, built on first use
    /// (std_defs.rs): one map, not a scan of every def per call (7% of a build's lowering).
    prelude_defs: std::cell::OnceCell<std_defs::StdDefs<'h>>,
    /// The class roots of the targets of `weak` fields, built on first use (weak_fields.rs
    /// `slot_target`).
    weak_targets: std::cell::OnceCell<FxHashSet<DefId>>,
    /// The classes declaring a `[Symbol.toPrimitive]` method, built on first use (`%s` of one,
    /// console_format.rs `own_to_primitive`).
    to_primitive_classes: std::cell::OnceCell<FxHashSet<DefId>>,
    /// The generic unions a method called through `any` by name returns, built on first use
    /// (any_generator.rs `generic_union_boxed`).
    any_call_unions: std::cell::OnceCell<FxHashSet<DefId>>,
    /// Report each use of a captured variable's cell to the debug runtime (`cell_checks`).
    cell_checks: bool,
    /// Lower std's allocator hooks with the first allocator call of each kind (`heap_hooks`).
    heap_hooks: bool,
    /// End `velt_main` and every exit with the checking allocator's report (`heap_checks`).
    heap_checks: bool,
    /// The target triple, for C and host functions (`LowerOptions::target`).
    target: String,
    /// CPU checks known while lowering (cpu_checks.rs).
    cpu_checks: cpu_checks::CpuChecks,
    /// Calls of C and host functions the target lacks: (the declaration, the calling function, the
    /// user code being lowered then, `user_site`).
    unavailable: Vec<(DefId, Option<DefId>, velt_common::Span)>,
    /// Deferred types an instantiation met that sema didn't reduce (`types.rs` `reduce_op`).
    unreduced: Vec<TyId>,
    /// Closures whose last parameter is a rest parameter (`abi.rs` `rest_tuple_params`).
    rest_closures: FxHashSet<DefId>,
    /// Errors only an instantiation shows: a spread of a generic value into a rest it can't
    /// serve (array/spread_param.rs), a cast to a type with a member the value's type lacks
    /// (any_cast_lacks.rs).
    instance_errors: Vec<velt_common::Diagnostic>,
    /// C functions called with a signature their symbol already has another one of (c_call.rs).
    c_clashes: Vec<velt_common::Diagnostic>,
    /// The symbols C functions declared (c_call.rs): a later extern of the same symbol with
    /// another signature is that clash, reported, not an internal error.
    c_symbols: FxHashMap<String, c_call::CDecl>,
    /// The statics of C variables (c_global.rs), by link symbol.
    c_globals: FxHashMap<String, StaticId>,
    /// `LowerOptions::jit`: C variables by their own symbols (c_global.rs).
    jit: bool,
    /// The C declarations whose signature clash is reported (once each).
    c_clashes_reported: rustc_hash::FxHashSet<DefId>,
    /// velt/ffi's hooks found so far (c_call.rs): each is looked up once per program.
    ffi_hooks: FxHashMap<&'static str, DefId>,
    /// Per user call site of a standard-library function, that function (call.rs): what an
    /// unavailable C function deep in std is reported as, at the user's call.
    std_calls: FxHashMap<velt_common::Span, DefId>,
    /// The 16-byte slot a `struct` returned in a register passes through (abi.rs `RegRet`).
    reg_slot_agg: Option<vir::AggId>,
    /// Lower no `await` steps (async_fn/await_order.rs): the program was lowered once and
    /// nothing in it can make a task's await word non-0.
    no_await_steps: bool,
    /// Lower no `await` steps in the entry's poll function (await_order.rs `entry_takes_no_steps`):
    /// only an inline `Promise.all` can raise the word, and the entry is only ever its task's root.
    entry_no_steps: bool,
    /// This pass only finds the counted types (`lower_program`): functions leave out the work
    /// that finds none, the versions of their view loops (view_unswitch.rs).
    facts_only: bool,
    /// Record the facts only the cycle analysis reads (closure environments by key, interface
    /// tables, generator states, where values are made: boxing/cycles*.rs). Set under
    /// `VELT_DEBUG_COUNTED`, the analysis's only user until the collector
    /// (docs/internals/design/cycles.md "The collector") is built, so other compiles do none of it.
    cycle_facts: bool,
    /// The functions of this facts-only pass whose view loops are left to version once the
    /// counted types are complete, and those of the functions being built (deferred_versions.rs).
    deferred: FxHashMap<FuncId, deferred_versions::Deferred>,
    deferred_new: Vec<deferred_versions::Deferred>,
    /// The functions whose view loops this pass versioned (`VELT_LOWER_PROFILE`).
    versioned: usize,
    /// Copy of the HIR type table, extended with substituted (monomorphic) types.
    types: TyTable,
    aggs: Vec<AggLayout>,
    externs: Vec<ExternFn>,
    extern_map: FxHashMap<String, ExternId>,
    /// The externs of variadic C calls passing a struct, one per call shape (`Cx::c_call_shape`).
    c_shapes: Vec<ExternId>,
    /// The tuple types the function being built writes in place, and those of its `Copy`
    /// parameters it only reads (boxing/tuples.rs).
    cur_tuple_writes: Vec<TyId>,
    cur_read_params: Vec<TyId>,
    statics: Vec<StaticData>,
    /// The module state's descriptor, once a slot is used (module_state.rs).
    module_desc: Option<StaticId>,
    /// The module state slots some code assigns as a whole, once asked (module_state.rs).
    reassigned_slots: Option<FxHashSet<hir::DefId>>,
    /// The fields of object types some code assigns, once asked (index_order.rs).
    assigned_fields: Option<index_order::AssignedFields>,
    /// The types whose keys are listed in another order than declared, once asked (key_order.rs).
    key_orders: Option<key_order::KeyOrders>,
    /// What each function may store, with what it calls, once asked (write_effects.rs).
    fn_writes: Option<write_effects::FnWrites>,
    /// The prelude's `Error` class, once looked up (js_string.rs).
    prelude_error: Option<Option<hir::DefId>>,
    /// The prelude's `TypeError` class, once looked up (any_not_fn.rs).
    prelude_type_error: Option<Option<hir::DefId>>,
    /// The prelude's top-level `await` mark (async_fn/suspend.rs).
    tla_mark: Option<Option<hir::DefId>>,
    static_map: FxHashMap<(Vec<u8>, u32), StaticId>,
    /// Each module constant table's stored elements (`table_read`): data and length, else `None`.
    tables: FxHashMap<hir::DefId, Option<(StaticId, usize)>>,
    /// Each static atomic's data so far, `None` for a global that is not one (static_atomic.rs).
    static_atomics: FxHashMap<hir::DefId, Option<StaticId>>,
    /// Each module-level `let`'s slot in the module state (its position in `ModuleState::slots`).
    slot_index: FxHashMap<hir::DefId, u32>,
    fut_header: Option<crate::vir::AggId>, // a heap future's header (raw_memory.rs `fut_header`)
    sched_tasks: bool, // the executor in Velt's hooks start promises or spawn tasks (sched.rs)
    sched_used: bool,  // a task or timer hook of the executor in Velt is called (module_state.rs)
    /// The observers of `await` steps (await_order.rs `OBSERVERS`, by the runtime function each
    /// stands for) the program calls as the executor in Velt's hooks, and whether it takes the
    /// steps as its hook (`sched_await_tick`): sched.rs.
    sched_observers: FxHashSet<&'static str>,
    sched_steps: bool,
    /// Did sema declare module_blocks.velt's hooks in its object (sched.rs `module_hook_live`)?
    module_hooks_declared: std::cell::OnceCell<bool>,
    /// The first `declare`d function of each symbol and name, built on first use (hook_calls.rs
    /// `hook_declared`): a scan per string copy and drop took 3% of a large debug build.
    hook_externs: std::cell::OnceCell<FxHashMap<&'h str, DefId>>,
    held: Option<Vec<(FuncId, Work)>>, // module state's accesses, until main is built (drain)
    statics_table: Option<StaticId>,   // the process statics' table, its release to fill in
    /// The class id number of each `struct` type with an interface table (class_test.rs
    /// `VALUE_IDS`), in the order the tables are made.
    value_ids: FxHashMap<TyId, u64>,
    /// Slots are filled as the worklist is processed.
    funcs: Vec<Option<Function>>,
    work_map: FxHashMap<Work, FuncId>,
    queue: VecDeque<(FuncId, Work)>,
    /// The glues that depend on the types `any` values hold (`AnyIface`, any_iface.rs, and
    /// `AnyNumeric`, any_number.rs), built last, each with the number of such types then.
    iface_glues: Vec<(FuncId, Work, Option<usize>)>,
    /// The glues `length` and `name` of function values go through (fn_shapes.rs).
    fn_tables: Vec<(FuncId, Work)>,
    /// Params given `noalias` or `frozen`, with their types, for `unfreeze_module_reach`
    /// (boxing/module_reach.rs); those of the function being declared until it is built.
    unique_params: Vec<(FuncId, u32, TyId)>,
    declared_unique: Vec<(u32, TyId)>,
    /// Functions currently being built (eager builds of poll functions detect recursion).
    building: FxHashSet<FuncId>,
    /// The functions built since it was set (kept.rs: what a splice lowered).
    built_log: Option<Vec<FuncId>>,
    /// Layout facts of every async function instance whose poll function has been built.
    asyncs: FxHashMap<(DefId, Vec<TyId>), async_fn::AsyncInfo>,
    /// Closure instances whose declared scalar params are passed by pointer: `Mutex.with`
    /// callbacks update the locked value in place.
    by_ref_params: FxHashSet<(DefId, Vec<TyId>)>,
    lay: layout::Layouts,
    /// Class tables and the glue slots code dispatches (glue/slot_uses.rs).
    glue_slots: glue::GlueSlots,
    /// Line tables when lowering with a source map (`lower_with`).
    locs: Option<srcloc::LocMap>,
    /// Debug types of source variables (`LowerOptions::debug_info`, debug_vars.rs).
    debug: Option<debug_vars::DebugTypes>,
    /// Memoized `tracks_caller` answers.
    tracked: FxHashMap<DefId, bool>,
    /// HIR nodes of the standard-library functions `tracks_caller` scanned (track_caller.rs).
    tracked_size: FxHashMap<DefId, usize>,
    /// Memoized `quiet` answers, per level (quiet.rs).
    quiet: FxHashMap<(DefId, quiet::Quiet), bool>,
    /// The fields written after their object was made, once asked (replaceable.rs).
    field_writes: Option<std::rc::Rc<replaceable::FieldWrites>>,
    /// The params that may reach a function value, once asked: the HIR doesn't change between
    /// passes, so a pass hands them on.
    value_params: Option<std::rc::Rc<velt_sema::value_params::ValueParams>>,
    /// Whether dropping a value of each type can run a `dispose` (replaceable.rs).
    dispose_types: FxHashMap<TyId, bool>,
    /// What direct callees write, once asked (replaceable.rs).
    callee_stores: FxHashMap<u32, Option<std::rc::Rc<replaceable::Stores>>>,
    /// Direct callees asked about, by `replaceable::CalleeId`.
    callees: Vec<(DefId, Vec<TyId>)>,
    /// Their ids, by definition and type arguments.
    callee_ids: FxHashMap<DefId, Vec<(Vec<TyId>, replaceable::CalleeId)>>,
    /// Interned static `VeltStr` objects (`static_str_object`).
    str_objects: FxHashMap<String, StaticId>,
    /// The records of the compiler's symbols (`Intrinsic::SymbolStatic`, symbols.rs).
    symbol_records: symbols::SymbolRecords,
    /// Types whose values carry a reference count in this pass (boxing/).
    boxing: boxing::Boxing,
    /// What [`Cx::number_of`] numbered so far.
    numbered: rustc_hash::FxHashMap<(program::Numbered, u32), u32>,
    /// Sharing facts observed in this pass (boxing/).
    facts: boxing::Facts,
    /// Set while a `Callee::Dyn` call looks up its entry in a generic slot's instantiation table
    /// (glue/generic_slots.rs): the only way a list of type arguments enters one.
    dyn_call_lookup: bool,
    /// Generic instances shared by shape in this pass (shape/).
    shapes: shape::Shapes,
    /// `Program::impls` indexes per interface (`impls_of`), built on first use.
    iface_impls: Option<FxHashMap<DefId, Rc<[u32]>>>,
    /// Finished `extend` lookups by `(interface, arguments, type)` (impl_lookup.rs), and bound
    /// checks through blocks (ext_exists.rs).
    ext_memo: FxHashMap<impl_lookup::MemoKey, Option<impl_lookup::Fit>>,
    exists_memo: FxHashMap<ext_exists::ExistsKey, bool>,
    /// Classes with a `clone()` of their own, and that method (`own_clone`, transfer.rs),
    /// found on first use.
    own_clones: Option<FxHashMap<DefId, DefId>>,
    /// Memoized `own_clone` answers per class type (only resource owners' are honoured).
    honoured_clones: FxHashMap<TyId, Option<DefId>>,
    /// Memoized `dyn_modes` per (interface, slot).
    dyn_modes_memo: FxHashMap<(DefId, u32), Option<Vec<hir::PassMode>>>,
    /// `holds_mutex` by type, depth and `atomic` (param_attrs.rs): a wide type repeats parts.
    mutex_memo: FxHashMap<(TyId, u32, bool), bool>,
    /// One type per anonymous object shape (types.rs `canon`).
    anon: types::AnonShapes,
    /// `hir::Program::generated` by work items' canonical type arguments (made on first use).
    generated_canon: Option<FxHashMap<(DefId, Vec<TyId>), DefId>>,
    /// The function whose instance is being built (for `nothing_clashes`).
    cur_def: Option<DefId>,
    /// The read mode of the function being built (`Work::Checked`, `Work::Read`).
    cur_mode: LkMode,
    /// Whether the function being built is a `Work::ReadOwn`, and one in a `Work::Deferred`.
    cur_own: bool,
    cur_own_deep: bool,
    /// For a `Work::ByMode` being built: the instance its entry calls in read mode.
    by_mode_target: Option<FuncId>,
    /// Each closure literal's function, and whether it is a `read` callback in read mode.
    closure_parents: FxHashMap<DefId, (Option<DefId>, bool)>,
    /// Functions whose instances made an option of an option with another nothing (`T | null`
    /// at `T = U | undefined`, or the reverse; types.rs `intern`), which this phase cannot
    /// represent (issue #930): reported, not lowered silently.
    nothing_clashes: Vec<Option<DefId>>,
    /// Deep copies of frozen values holding an `Atomic` (atomic.rs `note_frozen_copy`).
    atomic_copies: Vec<velt_common::Span>,
    /// The user code being lowered (atomic.rs `user_span`), for errors found in a standard
    /// library instance: the innermost expression of a user file, or else the user code that
    /// first requested the function being built.
    user_site: velt_common::Span,
    /// Per function, the `user_site` that first requested it.
    fn_sites: rustc_hash::FxHashMap<FuncId, velt_common::Span>,
    /// What instantiations show for the casts in generic code (any_cast_lacks.rs).
    inst: any_cast_lacks::InstanceFacts,
    /// The first `user_site` that shared each type, or borrowed it through a container
    /// (boxing `note_share`, `note_projection`): where a counted `Atomic` is reported.
    share_sites: rustc_hash::FxHashMap<TyId, velt_common::Span>,
    /// The locks the program shares by value (`counted_lock_diagnostics`).
    shared_locks: rustc_hash::FxHashSet<TyId>,
    /// The shared type each type `close_boxing` reached through shared values came from.
    share_from: rustc_hash::FxHashMap<TyId, TyId>,
    /// Non-zero while a prelude `Map`'s field types are substituted (`keeps_nothings_apart`).
    map_fields: u32,
    /// Whether calls get cleanup pads, and the last poll function's pad links (cleanup.rs).
    unwinding: cleanup::Unwinding,
}

/// Per-function lowering state.
struct FnLower<'c, 'h> {
    cx: &'c mut Cx<'h>,
    /// Type arguments substituted for `TyKind::Param` in the HIR being lowered.
    targs: Vec<TyId>,
    /// Building a glue function: its comparisons are counted where it is called (fresh_fns.rs).
    glue: bool,
    /// Writing the operand of a `ConcatToString`: an object takes its class's `String(x)` entry
    /// with the hint `"default"` (template.rs `push_formatted`, hooks.rs).
    concat_hint: bool,
    /// Generating the many-threads check's strict walk (glue/many.rs).
    many_strict: bool,
    locals: Vec<LocalDecl>,
    blocks: Vec<(Vec<vir::Stmt>, Option<Terminator>)>,
    /// The locals that hold an `f16`/`bf16` value (its bits), recorded in debug builds of the
    /// compiler for the check that no arithmetic, comparison or switch reads them (`half.rs`).
    half_locals: rustc_hash::FxHashSet<u32>,
    /// The callees this function's calls should inline (`vir::Function::inline_calls`).
    inline_calls: Vec<vir::FuncId>,
    /// Source locations parallel to `blocks`: per statement, and of the terminator.
    block_locs: Vec<(Vec<Option<SrcLoc>>, Option<SrcLoc>)>,
    /// Location recorded for statements emitted now (srcloc.rs).
    loc: Option<SrcLoc>,
    /// In a caller-tracking instance: the call site its panics report (`srcloc::ARG_LOC`: the
    /// one `caller_arg` points to).
    caller_loc: Option<SrcLoc>,
    /// In a caller-tracking instance that takes its caller's location as a parameter: that
    /// parameter, a pointer to the `Str` ` at <path>:<line>:<col>` (empty when unknown).
    caller_arg: Option<vir::Local>,
    /// A block is live once a live block jumps to it; dead blocks are pruned in `finish`.
    live: Vec<bool>,
    cur: BlockId,
    info: Vec<LInfo>,
    scopes: Vec<Scope>,
    out_ptr: Option<Local>,
    /// A `struct` result returned in a register (abi.rs `RegRet`): the slot `out_ptr` points
    /// into, whose `V128` the `return` hands back.
    reg_slot: Option<Local>,
    /// Concrete return type and thrown type of the function being lowered.
    ret_ty: Option<TyId>,
    throws: Option<TyId>,
    /// Shared `panic("division by zero")` blocks per panic location, built in `finish` if
    /// anything jumps to them.
    div_zero_bbs: Vec<(Option<SrcLoc>, BlockId)>,
    /// Locals bound by reference in patterns (they hold a pointer to the matched part).
    ref_bindings: FxHashSet<LocalId>,
    /// Locals that borrow a value other threads read at the same time: frozen params and the
    /// bindings by reference into them (frozen.rs).
    frozen: FxHashSet<LocalId>,
    /// While lowering the arguments of a call to a `Work::Frozen` instance: frozen arguments
    /// are borrowed as they are (frozen.rs).
    frozen_args: bool,
    /// The `BoxHold` the projection being lowered hands to the projection site lowered next
    /// (async_fn/sync.rs `projection_base`), which takes it.
    proj_hold: Option<async_fn::BoxHold>,
    /// The use of the field read lowered next, by its span, for the message of its slot test, and
    /// (`unset_deref`) the field read lowered next whose use reads through it (unset_reads.rs).
    unset_use: Option<(velt_common::Span, u32, unset_reads::UnsetUse)>,
    unset_deref: Option<(velt_common::Span, u32)>,
    /// The span of the store target lowered next: its slot isn't tested (unset_reads.rs).
    unset_exempt: Option<velt_common::Span>,
    /// The locals this function's code may change (frozen.rs `changed_locals`), once asked.
    changed: Option<FxHashSet<LocalId>>,
    /// Function params of a `Work::Frozen` instance given closure literals: their code
    /// (frozen.rs `KnownFn`).
    known_fns: FxHashMap<LocalId, frozen::KnownFn>,
    /// While binding a pattern into a frozen value: bindings take no shares (frozen.rs).
    frozen_binds: bool,
    /// While evaluating a place only to read it (`FieldPresent`): no write barrier.
    read_target: bool,
    /// The field read lowered next is about to be changed in place, reached by running code
    /// (caller_stores.rs `owner_barrier`): it puts the barrier on its owner.
    owner_write: bool,
    /// While an assignment is lowered: the box pointers of the array views its target goes
    /// through, written back after the store (array_view.rs), each with the element index
    /// written when the target is an element of it (only that element is written back).
    view_writes: Option<Vec<(Operand, TyId, Option<Operand>)>>,
    /// The next array dropped is a view's mirror, never a view itself (`Glue::MirrorDrop`).
    mirror_drop: bool,
    /// While an `AnyTo` with a text is lowered: the words its `TypeError` starts with
    /// (any_errors.rs).
    any_context: Option<String>,
    /// The `any` (place and type) a conversion out of it owns while it looks for a way to
    /// convert it: dropped before a `TypeError` is thrown (any_errors.rs `cast_failed`).
    cast_drop: Option<(Place, TyId)>,
    /// Converting a value a write through `any` stores in an integer type (any_number.rs).
    any_write: bool,
    /// The view bit tests and loops lowered, for versioning (view_unswitch.rs).
    view_loops: view_unswitch::ViewLoops,
    /// Where a string local's bytes are, with the number of scopes open where that was worked
    /// out: the entry goes when its block ends (str_data.rs).
    str_datas: Vec<(LocalId, Operand, usize)>,
    /// This function's read mode, once asked (rc.rs `lk_mode`).
    lk_mode: Option<Local>,
    /// Whether this body's own code depends on the read mode: it counts or writes a lock-set
    /// object (rc.rs `lk_split`).
    lk_needed: bool,
    /// A `Work::ByMode` instance's entry test (leave_levels.rs `by_mode_entry`): the block that
    /// asks, and the plain body's first block.
    by_mode_branch: Option<(BlockId, BlockId)>,
    /// This thread's `RwLock` reader state, once a `read` returned it (async_fn/sync.rs).
    rw_reader: Option<Local>,
    /// Whether this function runs in read mode (`Work::Checked`, `Work::Read`).
    mode: LkMode,
    /// A `read` callback that code outside read mode calls (`Work::ReadOwn`): the caller's
    /// variables it captured hold none of a store's objects.
    own_captures: bool,
    /// A `Work::ReadOwn` callback in a `Work::Deferred` instance (leave_levels.rs).
    own_deep: bool,
    /// The closure literal a `with`, `write` or `read` is about to call, and the read mode its
    /// code runs in.
    lock_callback: Option<(DefId, LkMode)>,
    /// The owned arguments being lowered go into the caller's containers in a `read` callback
    /// (call.rs `call_def`, caller_stores.rs `keep_for_caller`).
    args_to_caller: bool,
    /// The arguments being lowered (bit `i`: `args[i]`) that are the reader's containers a
    /// call changing the caller's containers changes (caller_stores.rs `kept_args_of`).
    kept_args: u64,
    /// The arguments being lowered (bit `i`: `args[i]`) the callee may change although they are
    /// passed `Borrow` (a modified param of a function also used as a value, call.rs
    /// `call_def`): they stay where they are, not held against later arguments.
    changed_args: u64,
    /// Those arguments as passed, handed back to the reader after the call (with whether each
    /// was the reader's own, referenced once: caller_stores.rs `hand_back`).
    kept_handed: Vec<(Operand, TyId, Option<Local>)>,
    /// Those of them the call's own values, dropped after that in the mode given.
    kept_drops: Vec<(Place, TyId, LkMode)>,
    /// What a `read` callback's body says, and how its stores go (caller_aliases.rs).
    read_info: caller_aliases::ReadInfo,
    /// With debug info: where the block declaring a local ends (debug_vars.rs).
    scope_ends: FxHashMap<LocalId, SrcLoc>,
    /// Set while lowering the body of an async function (a poll function).
    asyncx: Option<async_fn::AsyncCx>,
    /// The next call lowered is awaited or spawned right away: its promise is not started
    /// (async_fn/start.rs).
    lazy_call: bool,
    /// The next promise conversion lowered is an operand's before a later one that awaits: its
    /// wrapper awaits a view of the promise (async_fn/widen.rs, all_early.rs `converted_early`).
    view_widen: bool,
    /// While lowering a stabilized borrow (stabilize.rs): every counted object a place
    /// projection goes through is retained until the end of the statement.
    retain_hops: bool,
    /// Elements of arrays borrowed in place by the arguments being lowered when the array has
    /// no other reference: checked again just before the call (stabilize.rs).
    pending_borrows: Vec<stabilize::PendingBorrow>,
    /// While binding a pattern inside a counted value: owned bindings take shares (pattern.rs).
    share_binds: bool,
    /// Set by `consume_read` for the `consume` it calls: the new owner only reads the value, so
    /// copying a tuple out of a place there is not a second name for it (boxing/tuples.rs).
    read_copy: bool,
    /// While binding a pattern to a copy of the value destructured (matching.rs `let_pat`): a
    /// binding by reference into it names a copy of the part (pattern.rs `bind_local`).
    binds_copy: bool,
    /// While binding a destructuring `const` of a place others may change (matching.rs
    /// `let_pat`): bindings by reference take owned shares instead (pattern.rs).
    stable_binds: bool,
    /// While lowering the arguments of a spawned call: owned ones are transferred (transfer.rs).
    transfer_args: bool,
    /// The next call lowered is spawned through a function value, vtable or interface: its
    /// arguments are transferred (transfer.rs). Taken by that call before anything else.
    transfer_call: bool,
    /// The direct method call being lowered has a receiver of a proxiable class: once the
    /// receiver is lowered, a proxy with a `get` trap reads the method through it
    /// (proxy_method.rs), before the other arguments.
    proxy_recv: Option<(DefId, Vec<TyId>)>,
    /// The call being lowered is `super.m(args)` (`Program::super_calls`): its receiver is not
    /// read through a proxy (`call_def` takes it).
    super_call: bool,
    /// The location of the top-level `await` lowered last (velt_sema's `top_level_await.rs`
    /// marks each with `topLevelAwaitAt(site)`): a suspension from here on tells the executor it
    /// waits there (`schedTlaAt`, async_fn/suspend.rs), only when it really suspends.
    tla_site: Option<velt_common::Span>,
    /// Building `Glue::Same`: objects inside the compared values compare by identity (same.rs).
    same_mode: bool,
    /// Comparing with `Object.is` (`Intrinsic::SameValue`, `Glue::SameValue`): floats compare
    /// with JS's SameValue, `NaN` equal to itself and `0` unequal to `-0` (same.rs).
    value_mode: bool,
    /// Comparing as keys (`Intrinsic::KeyEq`: `Map` keys, `Glue::KeySame`): floats compare with
    /// JS's SameValueZero, as `Intrinsic::Hash` hashes them (glue/eq.rs).
    key_mode: bool,
    /// Building `Glue::BitsEq` / `Glue::BitsHash`: inside a `struct` value (#641), floats compare
    /// and hash by their bits, so `==`, `Map` keys and the hash all agree with a byte compare
    /// (a `NaN` equals itself when its bits match, `-0` is not `0`).
    bits_mode: bool,
    /// Lowering an expression checked outside any body (module_state.rs): the module state's
    /// initializer (`Some(0)`), or a class field's initializer, whose locals are renumbered
    /// from this index on (`consume_detached`). Those locals (the temporaries of a `Record`
    /// literal, ...) belong to no function body: declared at their `let` (`declare_init_local`).
    init_locals: Option<u32>,
    /// While lowering a class's constructor: the (concrete) class type, whose field
    /// initializers the constructor runs (ctor_init.rs).
    ctor_self: Option<TyId>,
    /// Classes whose initializers a `new` is inlining here (ctor_init.rs): a `new` of one of
    /// them inside them calls an out-of-line initializer function instead.
    init_stack: Vec<TyId>,
    /// Closures of this body only ever called here: their envs live in the frame (frame_envs.rs).
    frame_closures: FxHashSet<DefId>,
    /// `Intrinsic::ClosureSibling` locals only ever called: calls go straight to the member
    /// (frame_envs.rs).
    direct_siblings: FxHashMap<LocalId, DefId>,
    /// Closures of this body only ever called while it runs, the frame ones among them
    /// (frame_envs.rs `Found::called_here`).
    called_here: FxHashSet<DefId>,
    /// Variables of a `read` callback bound to what a captured variable of the caller holds and
    /// never assigned: dropped by the counts outside read mode (stmt.rs `let_stmt`).
    caller_bound: FxHashSet<LocalId>,
    /// The env param of the closure being lowered (`Intrinsic::ClosureSibling`).
    self_env: Option<Local>,
    /// This function loads an `Atomic` of a `shared` value, so it runs in an epoch section
    /// (epoch_sections.rs), unless it is one of `velt/sync/epoch`'s own (`epoch_exempt`).
    ref_loads: bool,
    epoch_exempt: bool,
    /// The entry's poll function, lowered without `await` steps (`Cx::entry_no_steps`).
    entry_no_steps: bool,
    /// The inline `Promise.all`s whose elements are being evaluated, outermost first.
    joins: Vec<async_fn::all_early::Started>,
    /// The drops being emitted are those of a pad of `poll_started_first`'s polls, which cancel
    /// the started children (`DropEntry::Run`).
    cancelling: bool,
    /// Lowering a method of the prelude's `Reflect`, where a proxy's reads reach their target:
    /// a read `any` cannot do yet names #823 (any_member.rs `any_get_str`).
    in_reflect: bool,
    /// The body of a function of a user module or of std/proxy: its operations on `any` throw
    /// what a proxy's trap throws, as velt_sema counts them (proxy_throws.rs).
    proxy_routes: bool,
    /// The body of a function of a user module or of a standard library module that calls
    /// through `any` on its caller's behalf (`ANY_CALL_MODULES`): its calls through `any` throw
    /// what the callee throws, as velt_sema counts them (any_threw.rs).
    any_call_routes: bool,
    /// Lowering the call of a slot that catches the callee's error (any_threw.rs
    /// `call_catching`): a `Proxy` method's error goes to its scope (`finish_ready_call`).
    slot_catch: bool,
    /// While the `finally` blocks of early-exit edges are lowered, the scopes each edge has left
    /// (`lo..hi`, drops.rs `run_finally`): none of them encloses the block's code.
    finally_left: Vec<(usize, usize)>,
    /// The held bases of the assignment target being formed, by the address of their HIR
    /// expression (index_order.rs `target_base`).
    held_targets: Vec<(usize, Operand)>,
    /// The body of a function of a user module (not the standard library's).
    user_body: bool,
    /// How an uncaught error is reported (frozen_mark.rs `UncaughtVia`).
    uncaught_glue: frozen_mark::UncaughtVia,
    /// How many objects are being built from a record's or object's members around this
    /// conversion (`any_record_fill`, `any_object_fill`): a member is filled the same way up to
    /// `any_record::FILL_DEPTH` deep, so a type that contains itself ends.
    record_fill: u32,
    /// The cleanup pads of this function (cleanup.rs).
    pads: cleanup::Pads,
    /// The operands of the expressions being lowered that are known not to diverge, by the
    /// address of their HIR expression, and the order they were added in, to remove them when
    /// their expression is done (never_operand.rs): each operand is looked through once.
    never_clean: rustc_hash::FxHashSet<usize>,
    never_clean_added: Vec<usize>,
}
