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
mod anon_recursive;
mod any;
mod any_added_props;
mod any_args;
mod any_array_proto;
mod any_await;
mod any_awaited;
mod any_borrowed;
mod any_builtin;
mod any_call_field;
mod any_cast_lacks;
mod any_checks;
mod any_collection_methods;
mod any_delete;
mod any_enum;
mod any_eq;
mod any_eq_unboxed;
mod any_errors;
mod any_exact;
mod any_field;
mod any_fits;
mod any_fn_props;
mod any_generator;
mod any_generic_fn;
mod any_get_builtin;
mod any_glue;
mod any_has;
mod any_has_builtin;
mod any_iface;
mod any_iface_adapters;
mod any_index_key;
mod any_index_match;
mod any_json_value;
mod any_kept;
mod any_keys;
mod any_known_source;
mod any_length;
mod any_literal;
mod any_member;
mod any_named_get;
mod any_not_fn;
mod any_nullish;
mod any_number;
mod any_object_fill;
mod any_object_proto;
mod any_own;
mod any_promise_cast;
mod any_proto_key;
mod any_proxy;
mod any_ready;
mod any_receiver;
mod any_record;
mod any_record_misfit;
mod any_reflect;
mod any_rest;
mod any_same_fn;
mod any_set;
mod any_set_site;
mod any_set_tested;
mod any_subclass;
mod any_symbol_fields;
mod any_threw;
mod any_to_record;
mod any_try_set;
mod any_tuple;
mod any_unbox_slow;
mod any_unbox_union;
mod any_union_object;
mod any_view;
mod apart_returns;
mod app_fn_values;
mod append;
mod array;
mod array_view;
mod array_view_index;
mod array_view_ops;
mod ask;
mod assign;
mod assign_target;
mod async_context;
mod async_fn;
mod atomic;
mod atomic_held;
mod atomic_ref;
mod atomic_str;
mod attempt;
mod awaited_reason;
mod bigint_eq;
mod bits;
mod boxes;
mod boxing;
mod fault_variants;
mod field_absent;
mod frozen_mark;
mod kept;
mod passes;
mod view_record;
pub use boxing::CountedSeed;
pub use kept::{other_types, Delta, KeptLowering, Refused};
pub use module_slot::{REFRESH, SLOT_INIT};
use passes::lower_program_kept;
pub(crate) use passes::{lower_program, lower_program_cycle_sites, lower_program_seeded};
pub use record::{AskedProgram, FnAsked, RECORDS as RECORDS_ASKED};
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
mod changed_params;
mod consts;
use consts::{cfunc, cint, ice, unit};
mod callee;
mod callee_stores;
mod caller_aliases;
mod caller_stores;
mod callers_own;
mod can_throw;
#[cfg(test)]
pub(crate) use can_throw::ignoring_errors_of;
mod cell_fields;
mod cells;
mod cfg;
mod checked_place;
mod class_ids;
mod class_order;
mod class_test;
mod cleanup;
mod clone_ring;
mod closure;
mod closure_assigns;
mod code_cache;
mod console;
mod console_format;
mod constant_fn;
mod copied_args;
mod cpu_checks;
mod ctor_init;
mod ctor_writes;
mod cursor_locals;
mod cx;
mod cyclic;
mod debug_vars;
mod decorators;
mod deferred_versions;
mod dispatch;
mod disposes;
mod drops;
mod drops_dispose;
pub(crate) mod entries;
mod entry;
mod entry_foreign;
mod epoch_sections;
mod error_exits;
mod error_keys;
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
mod known_branch;
mod known_calls;
mod lent_read;
mod lent_text;
mod lent_variant;
mod local_info;
mod loop_cells;
mod loop_element;
mod loose;
mod lower_profile;
mod moved_args;
mod native_threads;
mod never_args;
mod never_operand;
mod never_receiver;
mod never_seen;
mod ptr_memory;
mod raw_memory;
mod scan_intrinsics;
mod sched;
mod scope_stores;
mod slot;
mod state;
use state::{DropEntry, LInfo, LState, Scope, ScopeKind};
mod arg_moves;
mod compound_assign;
mod extern_args;
mod extra_keys;
mod extra_lists;
mod extra_members;
mod extra_spread;
mod extra_tags;
mod fn_rest_tuple;
mod fn_shapes;
mod fresh_fns;
mod frozen;
mod generated_bodies;
mod generic_lock_store;
mod glue;
mod half;
mod hand_result;
mod held_order;
mod held_types;
mod hidden_writes;
pub(crate) mod hook_calls;
mod hooks;
mod host;
mod impl_index;
mod impl_lookup;
mod index_order;
mod instance_unions;
mod intrinsic_parts;
mod intrinsics;
mod item_views;
mod job;
mod js_string;
mod json;
mod keep;
mod key_any;
mod key_order;
mod key_order_names;
mod key_order_word;
mod keys;
mod kinds;
mod late_answers;
mod layout;
mod leave_levels;
mod literal_accessors;
mod literal_method;
mod literal_moves;
mod match_switch;
mod matching;
mod math;
mod module_copy;
mod module_lock;
mod module_slot;
mod module_state;
mod names;
mod narrowed_paths;
mod numbering;
mod operand;
mod ops;
mod option_text;
mod param_any;
mod param_attrs;
mod part_copies;
mod pattern;
mod place;
mod plain_tuples;
mod primitive_guard;
mod program;
mod promise_payloads;
mod proxy_apply;
mod proxy_array;
mod proxy_call;
mod proxy_close;
mod proxy_getter;
mod proxy_member_call;
mod proxy_method;
mod proxy_routed;
mod proxy_throws;
mod proxy_typed;
mod proxy_union;
mod proxy_write;
mod quiet;
mod rc;
mod rc_tracked;
mod receiver;
mod record;
mod record_routed;
mod record_shaped;
mod record_view;
mod record_view_any;
mod record_view_caught;
mod record_view_drop;
mod record_view_own;
mod reg_args;
mod replaceable;
mod rest_tuple_args;
mod rest_tuple_params;
mod ret_abi;
mod rt;
mod rw_calls;
mod same;
mod saturated_int;
mod say;
mod scalar_ty;
mod sequence;
mod set_identity;
mod shape;
mod share;
mod simd;
mod spawn_args;
mod spawn_reach;
mod spread_object;
mod spread_source;
mod spread_update;
mod spread_word;
mod srcloc;
mod stabilize;
mod static_atomic;
mod std_defs;
mod stdout;
mod stmt;
mod str_box;
mod str_data;
mod strbuf;
mod stringify;
pub(crate) mod strings;
mod symbols;
mod system_views;
mod tables;
mod takes_out;
mod tell;
mod template;
mod text_errors;
mod this_fn;
mod thread_local;
mod thrown_value;
mod too_large;
mod track_caller;
mod tracked;
mod transfer;
mod transfer_map;
mod truthy;
mod tuple_rest_array;
mod tuple_rest_union;
mod tuple_view;
mod type_kinds;
#[cfg(test)]
pub(crate) use type_kinds::keeps_queries;
mod ty_memo;
mod type_spelling;
mod type_tests;
mod types;
mod undefined_array;
mod undefined_union;
mod unset_reads;
mod upcast;
mod view_options;
mod view_table;
mod view_unswitch;
mod void_fields;
mod weak;
mod weak_captures;
mod weak_fields;
mod weak_globals;
mod weak_object;
mod weak_view;
mod whole;
mod widen;
mod work;
mod work_defs;
mod write_effects;
mod zero;

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use std::rc::Rc;

use cx::Cx;
pub(super) use kinds::LkMode;
use kinds::ThunkKind;
use velt_sema::hir::{self, DefId, LocalId, TyId, TyTable};
use whole::Whole;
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
pub(crate) use impl_index::IFACE_WORK;
#[cfg(test)]
pub(crate) use lower_profile::PASSES;
#[cfg(test)]
pub(crate) use lower_profile::{CYCLE_EDGES, WALK_ANSWERS};

/// Per-function lowering state.
struct FnLower<'c, 'h> {
    cx: &'c mut Cx<'h>,
    /// Type arguments substituted for `TyKind::Param` in the HIR being lowered.
    targs: Vec<TyId>,
    /// Building a glue function: its comparisons are counted where it is called (fresh_fns.rs).
    glue: bool,
    /// A `ConcatToString` operand: an object takes its `String(x)` entry, hint `"default"`.
    concat_hint: bool,
    /// Generating the many-threads check's strict walk, or its scoped one (glue/many.rs).
    many_strict: bool,
    many_scoped: bool,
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
    /// What the function's type says it throws where it doesn't (can_throw/): thrown after all, it
    /// would be lost.
    never_throws: Option<TyId>,
    /// `Cx::user_site` where this function's code starts: the code that asked for it first, no
    /// place of its own.
    asked_from: velt_common::Span,
    /// Shared `panic("division by zero")` blocks per panic location, built in `finish` if
    /// anything jumps to them.
    div_zero_bbs: Vec<(Option<SrcLoc>, BlockId)>,
    /// Locals bound by reference in patterns (they hold a pointer to the matched part).
    ref_bindings: FxHashSet<LocalId>,
    /// The temporaries holding a share of the function value a call runs, each with the local of
    /// its counted environment (callee.rs `held_fn`).
    held_fns: FxHashMap<vir::Local, vir::Local>,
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
    /// What the scopes of the variables that read a field write (scope_stores.rs), once asked.
    scope_stores: Option<scope_stores::ScopeStores>,
    /// What names bound by reference refer to (lent_text.rs).
    refers: FxHashMap<hir::LocalId, lent_text::Refers>,
    /// Function params of a `Work::Frozen` instance given closure literals: their code
    /// (frozen.rs `KnownFn`).
    known_fns: FxHashMap<LocalId, frozen::KnownFn>,
    /// While binding a pattern into a frozen value: bindings take no shares (frozen.rs).
    frozen_binds: bool,
    /// The value just read is a variable's own, which lends it (checked_place.rs).
    checked_lent: bool,
    /// While evaluating a place only to read it (`FieldPresent`): no write barrier.
    read_target: bool,
    /// The field read lowered next is about to be changed in place, reached by running code
    /// (caller_stores.rs `owner_barrier`): it puts the barrier on its owner.
    owner_write: bool,
    /// The array operation lowered next is on an array that is still there once the elements it
    /// drops have run a dispose (`array/clear.rs`).
    outlives_drops: bool,
    /// While an assignment is lowered: the box pointers of the array views its target goes
    /// through, written back after the store (array_view.rs), each with what of it is: only the
    /// element written when the target is an element of it.
    view_writes: Option<Vec<(Operand, TyId, array_view::ViewFlush)>>,
    /// The next array dropped is a view's mirror, never a view itself (`Glue::MirrorDrop`).
    mirror_drop: bool,
    /// While an `AnyTo` with a text is lowered: the words its `TypeError` starts with
    /// (any_errors.rs).
    any_context: Option<String>,
    cast_fail: any_errors::CastFail, // Where a failed conversion goes: any_errors.rs `cast_failed`.
    /// Converting a value a write through `any` stores in an integer type (any_number.rs).
    any_write: bool,
    /// Converting the arguments of a program's own method called through `any`: an integer
    /// parameter takes them as a write does (any_ready.rs `any_method_params`).
    any_exact_args: bool,
    /// Converting a value a write or an argument passes: an object built from another's members
    /// keeps their numbers, or stops (any_kept.rs).
    keeps_members: bool,
    /// Tests of whether a type takes a value look at the first element of an array only, this many
    /// arrays deep (0: at every element; any_union_object.rs).
    first_items: u32,
    /// The code of the function value called, whose arrow's defaults its missing arguments take
    /// (fn_shapes.rs `arrow_default_into`).
    any_fn_code: Option<Operand>,
    /// The view bit tests and loops lowered, for versioning (view_unswitch/mod.rs).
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
    /// The function value of the adapter being made for a borrowed argument, which the adapter's
    /// environment refers to and doesn't own (closure/lent_adapter.rs).
    lent_capture: Option<crate::vir::Operand>,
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
    /// The function called next for a tuple that is taken apart at once, and what the instance being
    /// lowered returns when it is one of those (apart_returns.rs).
    apart_callee: Option<DefId>,
    apart_ret: Option<TyId>,
    /// The next call of the executor's own promises leaves its plain result (`awaited_leaf`).
    raw_leaf: bool,
    /// The error routed is what an awaited promise rejected with (any_promise_cast.rs
    /// `mistyped_reason`).
    awaited_error: bool,
    /// The function is `Glue::AnyErrorInto`, whose tests are its code (widen.rs).
    in_any_error_glue: bool,
    /// The return values of this synchronous function left unstarted (async_fn/lazy_return.rs).
    lazy_returns: Vec<*const hir::Expr>,
    /// The parameters and captures of a function that only returns a call's promise so: nothing
    /// else is stored in them (async_fn/hand.rs).
    own_params: Vec<LocalId>,
    /// The next call through `any` lowered is awaited at once, and, in its slot, whether the call
    /// is (any_awaited.rs).
    awaited_call: bool,
    awaited_result: Option<Operand>,
    /// The next promise conversion lowered is an operand's before a later one that awaits: its
    /// wrapper awaits a view of the promise (async_fn/widen.rs, all_early.rs `converted_early`).
    view_widen: bool,
    /// The last argument of the call lowered next is a generic rest's tuple, passed as its
    /// elements (`rest_tuple_args.rs`).
    spread_last: bool,
    /// While lowering a stabilized borrow (stabilize.rs): every counted object a place
    /// projection goes through is retained until the end of the statement.
    retain_hops: bool,
    /// Elements of arrays borrowed in place by the arguments being lowered when the array has
    /// no other reference: checked again just before the call (stabilize.rs).
    pending_borrows: Vec<stabilize::PendingBorrow>,
    /// Atomics whose address waits for the other arguments of their operation (atomic_held.rs).
    held_atomics: Vec<atomic_held::HeldAtomic>,
    /// While binding a pattern inside a counted value: owned bindings take shares (pattern.rs).
    share_binds: bool,
    /// Set by `consume_read` for the `consume` it calls: the new owner only reads the value, so
    /// copying a tuple out of a place there is not a second name for it (boxing/tuples.rs).
    read_copy: bool,
    /// While binding a pattern to a copy of the value destructured (matching.rs `let_pat`): a
    /// binding by reference into it names a copy of the part (pattern.rs `bind_local`).
    binds_copy: bool,
    /// While binding a declaration's pattern: which bindings by reference take owned shares
    /// instead (pattern.rs).
    ref_binds: pattern::RefBinds,
    /// While binding a pattern: does some code write a step on the way to the part?
    part_written: bool,
    /// While binding a pattern to a copy nothing else reaches (matching.rs `let_pat`): 2 for the
    /// copy itself, 1 for its parts, which no code can replace while their names live, and 0
    /// further in, where another name of the pattern may lead (`{ a, a: { b } }`).
    part_private: u8,
    /// While binding a pattern: what the code that runs while its names live writes (`None`:
    /// anything, replaceable.rs).
    part_stores: Option<std::rc::Rc<callee_stores::Stores>>,
    /// The variables that hold tuples known not to be views (plain_tuples.rs).
    plain_tuples: FxHashSet<vir::Local>,
    /// The function instance lowered, for what it writes (none for a closure, an async function
    /// or a generator, which others' code runs between the parts of).
    instance: Option<replaceable::CalleeId>,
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
    /// The function is one module state slot's initializer (`Work::ModuleSlot`).
    in_module_slot: bool,
    /// By local, those of that expression that need a drop flag (`FlagScan::flagged_in`).
    init_flagged: Vec<bool>,
    /// Those of that expression a pattern binds without owning them (matching.rs
    /// `borrow_bindings`), from the `match` until they are declared.
    init_lent: FxHashSet<LocalId>,
    /// While lowering a class's constructor: the (concrete) class type, whose field
    /// initializers the constructor runs (ctor_init.rs).
    ctor_self: Option<TyId>,
    /// Classes whose initializers a `new` is inlining here (ctor_init.rs): a `new` of one of
    /// them inside them calls an out-of-line initializer function instead.
    init_stack: Vec<TyId>,
    /// Closures of this body only ever called here: their envs live in the frame (frame_envs.rs).
    frame_closures: FxHashSet<DefId>,
    /// The variables the closures made so far may assign outside a cell (assign_target.rs).
    closure_written: FxHashSet<LocalId>,
    /// The variables whose replacement an assignment that runs now asks for, each with what is set
    /// then (assign_target.rs `Pinned::Replaced`).
    replacing: Vec<(LocalId, Local)>,
    /// The `const`s that hold a closure made in this function (write_effects.rs).
    const_closures: FxHashMap<LocalId, DefId>,
    /// `Intrinsic::ClosureSibling` locals only ever called: calls go straight to the member
    /// (frame_envs.rs).
    direct_siblings: FxHashMap<LocalId, DefId>,
    /// Closures of this body only ever called while it runs, the frame ones among them
    /// (frame_envs.rs `Found::called_here`).
    called_here: FxHashSet<DefId>,
    /// Variables of a `read` callback bound to what a captured variable of the caller holds and
    /// never assigned: dropped by the counts outside read mode (stmt.rs `let_stmt`).
    caller_bound: FxHashSet<LocalId>,
    /// The variables its closures assign by address, once asked (closure_assigns.rs).
    closure_assigned: Option<FxHashSet<LocalId>>,
    closure_changed: Option<FxHashSet<LocalId>>,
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
    /// The spread sources whose key order was read early (held_order.rs).
    held_orders: Vec<held_order::HeldOrder>,
    /// The copy of a spread's source that has the keys it kept where it stands, or null, by its
    /// variable (held_order.rs).
    kept_now: FxHashMap<hir::LocalId, Place>,
    /// The sources that variables of the compiler's name again (held_order.rs).
    named_again: FxHashMap<hir::LocalId, hir::Expr>,
    /// How the spread source the next statement declares is read (spread_source.rs).
    spread_reads: Option<velt_sema::spread_sources::Reads>,
    /// The spread literals whose kept keys an `Intrinsic::SpreadClaims` of the same span takes
    /// (extra_spread.rs), each with its sources' hidden fields or-ed where those were read before.
    spreads_late: Vec<(
        velt_common::Span,
        velt_sema::hir::spread_lit::SpreadLit,
        Option<Operand>,
    )>,
    /// The spreads' source variables declared so far.
    spread_vars: Vec<spread_source::SourceVar>,
    /// The body of a function of a user module or of a standard library module that calls
    /// through `any` on its caller's behalf (`ANY_CALL_MODULES`): its calls through `any` throw
    /// what the callee throws, as velt_sema counts them (any_threw.rs).
    any_call_routes: bool,
    /// Lowering a read through `any` by a name of the source that no object inherits
    /// (any_named_get.rs `any_get_name`).
    other_key: bool,
    /// The body of a function of a standard library module whose `catch` takes a conversion's
    /// `TypeError` (`CAST_CATCH_MODULES`), routed as in a user body (any_not_fn.rs).
    cast_routes: bool,
    /// A write to a proxy is lowered: the `TypeError` of one its `set` trap refuses may leave the
    /// function (any_not_fn.rs `leaves_with_faults`).
    refusing: bool,
    /// Lowering the call of a slot that catches the callee's error (any_threw.rs
    /// `call_catching`): a `Proxy` method's error goes to its scope (`finish_ready_call`).
    slot_catch: bool,
    /// While the `finally` blocks of early-exit edges are lowered, the scopes each edge has left
    /// (`lo..hi`, drops.rs `run_finally`): none of them encloses the block's code.
    finally_left: Vec<(usize, usize)>,
    /// How many exits that carry a value or an error were emitted (drops.rs `emit_exit`).
    carrying_exits: u32,
    /// Whether an error is what leaves the scopes (drops.rs `run_finally`).
    leaving: drops::Leaving,
    /// The held bases of the assignment target being formed, by the address of their HIR
    /// expression (index_order.rs `target_base`).
    held_targets: Vec<(usize, Operand)>,
    /// The `for (let …)` loops around the code (loop_cells.rs).
    for_heads: Vec<velt_sema::for_head::ForHead>,
    /// How many loop conditions the code is in (async_fn/suspend.rs `awaits_anew`).
    loop_conds: u32,
    /// The object the target being formed again lies in, read before the right-hand side, by the
    /// address of its HIR expression (assign_target.rs `place_after`).
    pinned_base: Option<(usize, Place)>,
    /// The body of a function of a user module (not the standard library's).
    user_body: bool,
    /// How an uncaught error is reported (frozen_mark.rs `UncaughtVia`).
    uncaught_glue: frozen_mark::UncaughtVia,
    /// Objects built from members around this conversion (`any_record_fill`, `any_object_fill`):
    /// a member is filled so up to `any_record::FILL_DEPTH` deep, so a type holding itself ends.
    record_fill: u32,
    /// Converting the members of an object copied into another layout (`any_object_fill`): no
    /// value is a union of number literals' (`any_holds_literal_member`).
    copied_members: bool,
    /// The conversion being made takes a string as an object with its `length`
    /// (`ObjectViews::strings`), until `any_string_fill` asks.
    string_site: bool,
    /// The object `any_object_fill` makes is of a string.
    string_fill: bool,
    /// The element of the innermost loop over a shared array its conversion may take
    /// (loop_element.rs).
    element: Option<loop_element::Element>,
    /// In `Glue::AnyUnbox`, the address of its memo's word (any_memo.velt), shared with callees.
    any_memo: Option<vir::Local>,
    /// In `Glue::AnyItemsFit`, the address of its note of the value it looks into (any_fits.rs).
    items_up: Option<vir::Local>,
    /// In `Glue::AnyMembersFit`, how many more objects in objects it looks into.
    fits_depth: Option<vir::Local>,
    /// The cleanup pads of this function (cleanup.rs).
    pads: cleanup::Pads,
    /// The operands of the expressions being lowered that are known not to diverge, by the
    /// address of their HIR expression, and the order they were added in, to remove them when
    /// their expression is done (never_operand.rs): each operand is looked through once.
    never_clean: rustc_hash::FxHashSet<usize>,
    never_clean_added: Vec<usize>,
}
