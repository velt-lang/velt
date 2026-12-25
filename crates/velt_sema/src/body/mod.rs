//! Pass 2: per-function name resolution + bidirectional type checking + desugaring into HIR.
//!
//! # Encoding decisions (other stages rely on these)
//! - **void `main`** (and every void fn) has `FnDef::ret == Unit`; no trailing `return` is inserted.
//! - **Use modes**: every read of a place has a `UseMode`. Copy types get `UseMode::Copy`.
//!   Non-Copy reads get `Move` for `let` initializers, `return` values, assignment RHS, literal
//!   elements/fields, `throw`, args to `Owned` params and ternary branches; `Borrow` for args to
//!   `Borrow` params, `console.log/error` args, operator operands, conditions and expression
//!   statements; `BorrowMut` for args to params and receivers known to be modified (intrinsics,
//!   setters, constructors); calls to user functions are patched once mutation is inferred.
//! - **Places** (`Local`/`Field`/`Index`/`UnwrapSome`/`Global`): the outermost node's mode says
//!   how the value is used; the base of a projection is `Borrow` (or `BorrowMut` when the
//!   projection is written / mutably borrowed) even for Copy base types. Moving a field out of a
//!   struct local (`Field { mode: Move }`) is a partial move: the other fields must still be
//!   dropped at scope end. Assignment places use `BorrowMut`.
//! - **Method calls** are `Call { Callee::Def(method, type_args), [receiver, args..] }`; the
//!   receiver uses the `this` pass mode (`Borrow`/`BorrowMut`, also for Copy types; `Owned` →
//!   `Move`/`Copy`). `type_args` = the owner's generics (class / extend block / interface +
//!   implementor) followed by the method's own.
//! - **Closures** capture into leading params (see `expr/closure.rs`); function values are
//!   `TyKind::FnPtr` and not Copy (they may own their captured state).
//! - **Ownership / mutation inference** runs after all bodies (`crate::ownership`): params start
//!   `Copy` / `Borrow` and may become `BorrowMut` or `Owned`; call sites are patched.
//! - **Strings**: `a + b` → `Call(Intrinsic::StrConcat, [a, b])`; `s += e` →
//!   `Assign { s, StrConcat(s (Borrow), e) }`. `StrConcat` operands may be owned temporaries.
//! - **Templates**: left fold of `StrConcat` over the non-empty parts; string-typed `${e}` parts are
//!   used directly (Borrow), others wrapped in `ToString` (any printable type). A template with no
//!   parts is `Lit("")`; exactly one string `${e}` is `StrConcat(Lit(""), e)` (a fresh value).
//! - **`++`/`--`**: as a statement → `CompoundAssign { Add|Sub, place, 1 }`. Prefix as a value →
//!   `Block { [CompoundAssign], value: place read }`. Postfix as a value →
//!   `Block { [Let tmp = place; CompoundAssign], value: Local(tmp) }` (tmp named `<postfix>`).
//! - **`for(init; cond; step)`** → `Block { init; While { cond, body, step } }`; missing cond →
//!   `Lit(true)`. **`do body while (c)`** → see the hir.rs header (two forms).
//! - **Ternary** → `ExprKind::If`. Statement `if` without braces is a one-statement block.

mod added_bodies;
mod any_branches;
mod any_cases;
pub(crate) mod any_fallback;
mod any_loops;
mod any_take;
mod arrow_scans;
pub(crate) mod asked_defaults;
mod asked_guards;
mod assign_ends;
mod assign_narrow;
pub(crate) mod assigned;
mod callable_later;
mod cast_narrowed;
mod checked_copies;
pub(crate) mod closure_arrays;
mod closure_assigned;
pub(crate) mod closure_group;
mod comma;
mod const_borrow;
mod consume;
mod copied_locals;
mod ctor;
mod ctor_first_write;
pub(crate) use ctor_first_write::first_writes as ctor_first_writes;
pub(crate) mod dead_code;
pub(crate) mod defaults;
mod detached_closures;
mod discriminant_facts;
mod driver;
pub(crate) mod element_movers;
mod eq_local_facts;
pub(crate) mod expr;
mod field_narrow;
mod field_tokens;
pub(crate) mod flat_uses;
mod fn_cx_helpers;
pub(crate) mod for_any;
mod for_await;
mod for_entries;
mod for_helpers;
mod for_in_nullable;
pub(crate) mod for_in_proxy;
mod for_in_quiet;
mod for_in_record;
mod for_iter;
mod for_map;
mod for_map_held;
mod for_start;
mod for_tuple;
mod forward_consts;
mod forward_trials;
mod fractions;
mod frame;
mod gated;
mod generated_bodies;
mod generators;
mod global_narrow;
mod guard_consts;
mod index_keys;
mod inline_markers;
mod inside;
pub(crate) mod iter_helpers;
mod joined_literal;
pub(crate) mod kept_literals;
mod key_narrow;
mod late_consts;
pub(crate) mod late_returns;
pub(crate) mod lazy_std;
pub(crate) mod literal_hosts;
pub(crate) mod literal_locals;
mod local_kind;
mod lock_copy;
mod loop_facts;
use loop_facts::LoopCx;
pub(crate) mod number_reads;
mod type_guards;
mod weak_copy;
mod weak_globals;
mod weak_locals;
pub(crate) use generators::GenCopy;
pub(crate) use lock_copy::{
    captured_fn_lock_copy_error, copies_for_task, fn_lock_copy_error, lock_copy_error,
};
pub(crate) use weak_copy::{weak_capture_error, weak_copy_error, weak_copy_error_as, Held};
mod chain_eq_facts;
mod chain_facts;
mod literal_patterns;
pub(crate) mod literal_unions;
mod locals;
mod loop_source;
mod loops;
pub(crate) mod made_again;
mod meet_narrowing;
pub(crate) mod moved_const;
mod moved_elements;
mod must_return;
pub(crate) mod narrow;
mod narrow_falsy;
mod narrow_generic;
mod narrow_join;
mod nested_pattern;
pub(crate) mod never_params;
mod object_rest;
mod once_errors;
mod param_patterns;
mod pattern;
mod pattern_defaults;
mod pattern_tuples;
pub(crate) mod places;
mod predicate_covers;
mod predicate_unrelated;
mod predicates;
mod primitive_tests;
mod promise_state;
mod property_pattern;
pub(crate) mod pure_hooks;
pub(crate) mod pure_identity;
pub(crate) mod pure_init;
mod readonly_arrays;
pub(crate) mod recheck;
mod recheck_parts;
mod record_writes;
pub(crate) mod recursion;
mod redefined_inits;
mod return_stmt;
pub(crate) mod returns;
mod scopes;
mod shown_objects;
mod stmt;
pub(crate) mod stmt_shapes;
mod stored_all;
pub(crate) mod tag_tests;
mod this_patterns;
mod tuple_cast_reads;
mod tuple_length;
pub(crate) use readonly_arrays::is_readonly_array;
pub(crate) use readonly_arrays::{is_readonly_type, NUMBER_RECORD};
pub(crate) use stmt_shapes::closure_def;
pub(crate) mod switch;
mod unsafe_code;
pub(crate) use unsafe_code::unsafe_fn;
mod untyped_let;
pub(crate) mod using;
mod void_local;
mod want;
mod written_type;
mod yield_infer;

use self::expr::open_union_args::UntoldCall;
use self::expr::trial_memo::NamedLocal;
use rustc_hash::FxHashMap;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{Bound, FnKind, ThrowSrc};
use crate::hir::{self, DefId, LocalDef, LocalId, TyId};
use crate::resolve::TyEnv;

pub(crate) use added_bodies::check_added;
pub(crate) use defaults::iface_defaults;
pub(crate) use defaults::{gives_nothing, param_defaults};
pub(crate) use driver::{check_bodies, ensure_body, ensure_global, finish_bodies, printable};
pub(crate) use expr::arrays_written_again;
pub(crate) use expr::REPORTED;
pub(crate) use frame::Frame;
pub(crate) use generated_bodies::check_generated;
pub(crate) use local_kind::LocalKind;
pub(crate) use once_errors::{field_defaults, field_init_type};
pub(crate) use pattern_defaults::{REST_SYMBOLS, UNDEFINED_OR};
pub(crate) use promise_state::{holds_promise_by_value, promise_in_state};
pub(crate) use scopes::{Adopted, CaptureCx, Excluded, Scope, ADOPT_LABEL};
pub(crate) use want::{OptionalSlot, Want};

pub(crate) struct FnCx<'a, 'm> {
    pub cx: &'a mut Ctx<'m>,
    pub module: usize,
    /// Generic params in scope (for annotations inside the body).
    pub env: TyEnv,
    pub bounds: Vec<Vec<Bound>>,
    /// Type bounds of the generic params in scope (`Generics::constraints`).
    pub constraints: Vec<Option<TyId>>,
    /// Name of the enclosing top-level function (for closure names).
    pub fn_name: String,
    /// What checking the arguments of calls in std's bodies by units noted, by the call's span
    /// (`expr::default_args::ArgNote`, #3789), until their call takes them.
    pub undefined_args: Vec<(velt_common::Span, expr::default_args::ArgNote)>,
    /// The type a union gives a literal's property value, by its span (`expr/union_context.rs`).
    value_context: FxHashMap<Span, TyId>,
    /// Type whose body is being checked (methods, constructors, defaults, field initializers):
    /// its `private` members are accessible.
    pub owner: Option<DefId>,
    /// The function whose body is being checked, if it is a declared function (for a nested
    /// one, `Ctx::enclosing_class` gives the class whose body it is in).
    pub body_def: Option<DefId>,
    /// Does it move elements of an array (`moved_elements`)? Found when it is asked.
    pub moves: std::cell::OnceCell<bool>,
    /// The variables and field paths it hands to code that may do so (`moved_elements`).
    handed_over: std::cell::OnceCell<moved_elements::Handed>,
    /// Its variables that may hold a fraction (`fractions`). Found when it is asked.
    fractions: std::cell::OnceCell<rustc_hash::FxHashSet<String>>,
    /// Its `s[i]` known to be inside the string (`inside`). Found when it is asked.
    inside: std::cell::OnceCell<rustc_hash::FxHashSet<velt_common::Span>>,
    /// What the body is checked as depended on the program having `Proxy` ([`Self::uses_proxy`]).
    pub asked_proxy: std::cell::Cell<bool>,
    /// In a static method using `this` or `super` (`collect::static_this`): the class `this`
    /// is, and the class declaring the method (whose base `super` is).
    pub static_this: Option<(DefId, DefId)>,
    /// In a static method of an `extend` block of a primitive type: the type's name and the
    /// type, what `this` is (`expr::primitive_statics`).
    pub this_primitive: Option<(&'static str, TyId)>,
    /// Locals of the functions enclosing a nested declaration (see `collect::nested`).
    pub enclosing_locals: Vec<String>,
    /// The body is a local generic arrow function (checked as a nested function).
    pub generic_arrow: bool,
    /// The functions with a `this` parameter whose value (a `ThisFn` forwarding to them,
    /// `expr::this_param`) is being checked: a read of one inside is no value again.
    pub this_fn_forwarding: Vec<DefId>,
    pub program_valued_ifaces: expr::ProgramValued,
    pub f: Frame,
    /// Enclosing frames of the closure being checked (innermost last).
    pub outer: Vec<Frame>,
    /// The arrow being checked is an argument of a JS API function called from user code
    /// (`numbers::is_js_api`): per parameter, whether the signature declares it an integer (an
    /// index), which makes it a number in the arrow's body when unannotated.
    pub std_callback: Option<Vec<bool>>,
    /// The parameters (by name span) of `new Promise` executors holding the prelude's `resolve`
    /// and `reject`, and the `const`s holding them (`throws::std_values`).
    pub executor_params: rustc_hash::FxHashSet<Span>,
    /// An arrow whose parameters without a type are `any` (`dynamic_member.rs`).
    pub any_callback: Option<Span>,
    /// Operands of reflective operations (`Object.keys`, `in`, `Object.hasOwn`, spreads, ...),
    /// whose class instance brands are checked as their classes (`brand_members.rs`).
    pub instance_args: rustc_hash::FxHashSet<velt_syntax::ast::NodeId>,
    /// The arrow checked next is a `then` / `catch` / `finally` callback: its result type is
    /// its own (`FnState::never_end`).
    pub promise_callback: bool,
    /// The value being checked fills slot `.1` of interface `.0` in an object literal implementing
    /// it, and is written at `.2` (`expr/iface_object.rs`): a closure written there records
    /// what it throws for the slot before its error type is computed.
    pub literal_slot: Option<(DefId, u32, Span)>,
    /// The object-literal method written at `.0` takes the object it is called on, of type
    /// `.1`, as its `this` parameter (`expr/literal_this.rs`).
    pub method_this: Option<(Span, TyId)>,
    /// In a member's copy for another `this` (`expr/literal_receiver.rs`).
    pub receiver_copy: bool,
    /// Hidden temporaries of the call being checked, evaluated before it (`spread_args`): the
    /// call's expression is a block with these first (`FnCx::expr`).
    pub call_temps: Vec<hir::Stmt>,
    /// The argument of the `Promise.all`-like call whose array form is on trial
    /// (`expr::promise_tuple`): that call takes no tuple form meanwhile.
    pub array_form_trial: Option<velt_common::Span>,
    /// The write being checked is `Object.defineProperty`'s (`expr/object_define.rs`): on a
    /// frozen object it throws Node's error for a definition (`expr/frozen_write.rs`).
    pub defining: bool,
    /// The tuple places of an assignment target `p![i]` / `(p as T)[i]` that writes in place
    /// (`expr/assign_paths.rs`), outermost last: checked again, in order, after a right-hand
    /// side with effects.
    pub held_recheck: Vec<expr::assign_paths::HeldRecheck>,
    /// The span of the call being checked when its function or receiver has effects
    /// (`getf()(...t)`): a spread's hidden temporary would run before it (`spread_args`).
    pub callee_effects: Option<Span>,
    /// The span of the callback arrow of a timer call (`setTimeout(() => …, ms)`) that is not
    /// `async`: it is checked as an async arrow (`expr/timer_task.rs`).
    pub void_task: Option<Span>,
    /// The executor of the `new Promise` being checked, when what it throws adds to the errors
    /// the promise rejects with (`expr/promise_new.rs`).
    pub open_executor: Option<Span>,
    /// An arrow whose rest parameter is checked as an ordinary last parameter holding the
    /// packed arguments (`expr/rest_shapes.rs`).
    pub packed_rest: Option<Span>,
    /// The arrow (by span) checked next as the rest entry of a hidden arrow, with its
    /// parameters' types (`expr/hidden_entry.rs`).
    pub rest_entry: Option<(Span, Vec<TyId>)>,
    /// The fixed and required parameter counts of the function the next wrapper calls
    /// (`expr/callback.rs` `wrap`), which takes parameters the wrapper's type doesn't list: the
    /// wrapper gets a rest entry (`expr/hidden_entry.rs`), and `entry_made` says it did.
    pub wrap_entry: Option<(usize, usize)>,
    pub entry_made: bool,
    /// A method value's function type, where it is read, its method's parameter count and its
    /// callee (`recv.m`), when the method takes parameters the type doesn't list
    /// (`expr/method_value.rs` `bound_parts`): its arrow gets a rest entry.
    pub method_hide: Option<(TyId, Span, usize, velt_syntax::ast::Expr)>,
    /// A timer's callback that is a function value, not an arrow (`expr/callback.rs`).
    pub task_callback: Option<Span>,
    /// The member of a union of function types each arrow (by span) was typed by, for the
    /// members it was tried against and the types of the locals it names (`expr/closure.rs`).
    pub member_choices: FxHashMap<(Span, Vec<TyId>, Vec<NamedLocal>), TyId>,
    /// The type arguments each call that may give back a wrapper had when its arguments were checked
    /// again (`expr/wrapped_args.rs`).
    pub wrapper_calls: FxHashMap<expr::wrapped_args::WrapperCall, Vec<Option<TyId>>>,
    /// While an arrow (by span) is tried against a `void` member of a union of function types:
    /// whether its expression body gave a promise, which that member would drop (#3644).
    pub dropped_promise: Option<(Span, bool)>,
    /// How many remembered trials (`expr/trial_memo.rs`) are running, what each answered, and the
    /// types of the arrows checked inside them.
    pub memo_trials: u32,
    /// In a trial of a call's object, how many functions that is in (`expr/this_fn_call.rs`).
    pub object_trial: Option<usize>,
    /// The variables whose hidden one the assignment being checked sets (`expr/cast_null.rs`).
    null_set: Vec<String>,
    /// Has a variable of this function (or one it is in) a hidden one?
    null_flags: bool,
    /// The casts and names, by span, that give `undefined` for a `null` (`expr/cast_null.rs`).
    null_ok: Vec<Span>,
    /// The operand tested next is the left one of a `&&` whose value is used.
    null_kept_by_and: bool,
    /// The value being checked is not a cast's `null` (`expr/cast_null.rs`).
    null_flag_read: bool,
    pub trial_answers: FxHashMap<(Span, TyId, Vec<NamedLocal>), Option<TyId>>,
    /// The calls whose expected union its order didn't fit, and whether leaving its type
    /// parameters open did (`expr/open_union_args.rs`).
    pub untold_calls: FxHashMap<Span, Vec<(UntoldCall, bool)>>,
    pub trial_closures: FxHashMap<(Span, Option<TyId>, Vec<NamedLocal>), TyId>,
    pub arrow_trials: FxHashMap<(Span, Vec<NamedLocal>), TyId>,
    /// The type of each `Promise.all`-like call's tuple form (by its argument) checked without
    /// errors, which a remembered trial takes without checking the call again
    /// (`expr/promise_tuple.rs`).
    pub tuple_trials: FxHashMap<(Span, Vec<NamedLocal>), TyId>,
    /// How each string concatenation's operand checked inside another one (and to what type),
    /// how many are being checked, how many of their trials are running, and what the decided
    /// ones inside the current check gave (`expr/concat_hint.rs`).
    pub concat_choices: FxHashMap<(Span, Vec<NamedLocal>), (expr::concat_hint::ConcatChoice, TyId)>,
    pub concat_depth: u32,
    pub concat_trials: u32,
    pub concat_marks: expr::concat_hint::ConcatMarks,
    /// Whether a `catch` body (by span, with the enclosing locals it names as they read) takes
    /// Node's `TypeError` (`expr::catch_any`), by the type its variable would have: decided once, not once per trial check of an
    /// enclosing `catch` body (exponential in their nesting).
    pub catch_choices: FxHashMap<(Span, Vec<NamedLocal>, TyId), Option<TyId>>,
    /// What a `throw e` of such a `catch`, at its span, counts as thrown (`keep_rethrown`), and
    /// the spans of those found.
    pub rethrow_types: FxHashMap<Span, TyId>,
    pub rethrow_spans: rustc_hash::FxHashSet<Span>,
    /// How the program uses the reads by an asserted key, and the names declared from them
    /// (`expr/key_tests.rs`).
    pub key_uses: rustc_hash::FxHashMap<Span, expr::KeyUse>,
    pub key_body: expr::KeyBody,
    /// The spans of the typed proxy field reads and writes counted as throwing their trap's
    /// error (`expr::proxy_field_errors`): a `catch` taking Node's `TypeError` doesn't weigh
    /// them (`expr::catch_any`), as they are never a compile error.
    pub proxy_field_spans: rustc_hash::FxHashSet<Span>,
    pub object_elems: expr::ObjectElems,
    /// What scans of each arrow's syntax found (`arrow_scans`).
    pub arrow_scans: arrow_scans::ArrowScans,
    /// Checking an expression outside any body (a field initializer, a parameter default, a
    /// module-level constant): it has no frame to hold temporary locals (`driver::detached`).
    pub detached: bool,
    /// The arrow (by span) that an adapter outside any body calls in place, and the function
    /// type it is checked as (`callback::immediate_wrapper`).
    pub immediate_hint: Option<(Span, TyId)>,
    /// The call about to be checked is `new Map(...)` / `new Set(...)`: an iterable argument
    /// for its array parameter is collected into an array (`consume.rs`).
    pub collect_iterable_args: bool,
    /// The call about to be checked is of an async function: its defaults that may throw
    /// reject the call's promise (`expr/async_defaults.rs`).
    pub guard_async_defaults: bool,
    /// The span of the operand of the `await` being checked, and of a guarded call there whose
    /// held arguments `await_expr` puts first (`expr/async_defaults.rs`).
    pub awaited_call: Option<Span>,
    pub split_await: Option<Span>,
    /// The call about to be checked is a weak operation of the prelude's `WeakMap`, `WeakSet`
    /// or `WeakRef`: its first argument is a weak key (`dynamic.rs` `weak_key_coerce`).
    pub weak_key_args: bool,
    /// The `new C(...)` being checked is a species copy (`expr/species.rs`): the class's own
    /// construction, which JavaScript makes whatever the constructor's access modifier.
    pub species_ctor: bool,
    /// The compound assignment or update being checked has an asserted target
    /// (`crate::asserted_targets`), until its read uses the mark (`expr/asserted_rmw.rs`).
    pub asserted_target: bool,
    /// The keys `"k" in x` found in an `object` (`Fact::HasKey`).
    pub known_keys: Vec<String>,
    /// The call about to be checked is of a host or C function: its buffer parameters take
    /// views too (`system_args.rs`).
    pub system_args: bool,
    /// ...and which C function it calls, if one (`expr::native_handle_args`: handles).
    pub c_args: expr::CCall,
    /// A C function's `Ptr<T>` argument being checked, and the C function it is for (handles).
    pub c_handle_arg: Option<(Span, expr::CCall)>,
    /// Checking the `Object.keys(x)` of a plain value inside the typed proxy hooks (`proxy.rs`).
    pub proxy_keys_inner: bool,
    /// Checking the branch of the typed proxy hooks taken when `x` is one (`proxy.rs`
    /// `proxy_split`): `x`, a proxy, holds none of its type's fields, so it may become an `any`
    /// even when the type holds a lock.
    pub typed_proxy_branch: bool,
    /// The `any` being converted is an object literal with accessors, which its object type views
    /// (`object_view_cast.rs`): no copy of it is made, so a `Partial<I>` takes it too.
    pub literal_view: bool,
    /// The keys the spread being checked leaves out, those an object pattern took before its
    /// `...rest` (`object_rest.rs`): a proxy's traps don't run for them.
    pub rest_taken: Vec<String>,
    /// The source of the spread just read, whose type has no field for the plan (`FnCx::plan_sources`).
    pub fieldless_source: Option<hir::Expr>,
    pub spread_base: Option<(hir::Expr, Option<hir::Expr>)>, // It to read again, and is it there?
    /// The literal being checked is such a `...rest`: it leaves fields out on purpose.
    pub making_rest: bool,
    /// How many `unsafe { … }` blocks and expressions lexically enclose the code being checked:
    /// closures inside one are unsafe code too, a nested `function` is not (`unsafe_code.rs`).
    pub unsafe_depth: u32,
    /// The explicit type arguments of the call about to be checked (at the first span): the
    /// slot each fills and its span, where a type bound it breaks is reported (`tsc` TS2344).
    pub explicit_type_spans: Option<(Span, Vec<(usize, Span)>)>,
    /// The result type of the overload signature whose body is checking its call of the
    /// implementation (`overload_call::signature_value`), taken by that call
    /// (`signature_slots`): it fixes the implementation's type parameters nothing else fixes.
    pub signature_result_hint: Option<TyId>,
    /// The implementation's type parameters that call left unfixed although its result
    /// mentions them (`signature_slots`).
    pub signature_unfixed: Vec<String>,
    /// What calls of overload sets with an `any` argument keep.
    pub overload_any: expr::OverloadAny,
    /// While a signature's call of its implementation is checked (not its result's
    /// conversion): where `signature_part` notes a mismatch of an argument.
    pub in_signature_call: bool,
    /// Where a value is given for an optional parameter (or one with a default) or an optional
    /// field: an `undefined` there is a limit of this phase of #930, not a type error
    /// (`expr/lit.rs` `optional_slot_error`).
    pub optional_slots: Vec<(Span, OptionalSlot)>,
    /// Reads of locals with a refused fact (`closure_assigned`), for notes on errors there.
    pub refused_reads: Vec<(Span, closure_assigned::Refused)>,
    /// A variable read that a null or truthiness test makes (`if (x)`, `x == null`): it reads
    /// the variable as it is, without the check `checked_narrowed_read` adds.
    pub raw_read: Option<Span>,
    /// By loop, the variables that lose in it what was known before it (`loop_facts`).
    pub widened_loops: rustc_hash::FxHashMap<Span, Vec<String>>,
    /// The next loop entered leaves what its `continue`s and `break`s know in `loop_exits`.
    pub asks_exits: bool,
    pub loop_exits: Option<loop_facts::LoopExits>,
    /// The array elements that did not fit the type the first one gave, with that type
    /// (`mixed_elem`).
    pub checked_alone: rustc_hash::FxHashSet<(Span, TyId)>,
    /// The optional chain being checked may give `undefined` for a view of a nothing in a slot
    /// whose type has none (`nothing_slot.rs`): its value is expected where `undefined` fits.
    pub chain_nothing: bool,
    /// The reads `s[i]` of strings, which may be past the end.
    pub index_reads: expr::str_index::IndexReads,
    /// The expression a condition, `!` or a ternary's test checks (`test_operand` with a `bool`
    /// expected): only its value's truthiness is used, so `undefined` fits there.
    pub test_span: Option<Span>,
    /// The object of an optional link whose chain takes `undefined` (nothing_slot.rs): an inner
    /// chain there short-circuits with it, as `f?.inner?.v` does as a whole in JavaScript.
    pub chain_span: Option<Span>,
    /// The expressions an operand's value comes from (`chain_operand`): the right side of an
    /// inner `??`, `||` or `&&`, a ternary's branches. An optional chain there takes `undefined`.
    pub flow_spans: Vec<Span>,
    /// The same span when it is the object of an outer link, not a printed value
    /// (`FnCx::link_object`).
    pub link_span: Option<Span>,
    /// A member read of an assertion, `(u as M).f`, that is only tested (a condition, a
    /// nullish or `typeof` test): the value read is tested as it is (`expr/cast_member.rs`).
    pub cast_member_test: Option<(Span, expr::CastTest)>,
    /// Operands of a relational or arithmetic operator (not `+`) that are `(u as M).f` reads:
    /// a number field a member lacks reads as `NaN` there, which gives what Node's `undefined`
    /// gives (`expr/cast_member.rs`).
    pub cast_member_numbers: Vec<Span>,
    /// Operands of an equality and `switch` values that read a field of an assertion: one of a
    /// literal type gives the value itself there (`expr/cast_literal.rs`).
    pub cast_literal_reads: Vec<Span>,
    /// Reads that need the payload of a narrowed module variable, field path or checked copy:
    /// receivers, callees, operands of arithmetic and comparisons, spreads (`global_narrow`).
    pub payload_spans: Vec<Span>,
    /// The objects of member reads and calls every member of their union has alike
    /// (`global_narrow::member_receiver`).
    pub shared_receivers: Vec<Span>,
    /// Reads whose value is used as it is (`"a" + x`): not taken as a payload.
    pub as_is_spans: Vec<Span>,
    /// A field read that is the operand of a type test (`typeof o.f`, `o.f instanceof C`,
    /// `o.f === lit`): it reads the field as narrowed, without converting it to the union of the
    /// members left (`field_narrow`).
    pub field_test: Option<Span>,
    /// A narrowed field read is being converted to the union of the members left
    /// (`field_narrow`): a member ruled out means the field changed since the test.
    pub field_retag: bool,
    /// The expression being checked is the object of a member read (`body::expr::union_view`).
    pub view_receiver: bool,
    /// The arrow being checked as the operand of a type assertion (`callables`).
    pub asserted_fn: Option<Span>,
    /// The object literal being checked as the operand of a type assertion (`member_cast`):
    /// its values convert to the fields' types as assertions do (`asserted_field`).
    /// A conversion to an overload set, made in a closure of its own where no frame holds its
    /// temporaries, is written with `as` (`overload_set_casts.rs` `in_frame`).
    pub framed_cast: bool,
    pub asserted_lit: Option<Span>,
    /// Names read before their later declaration in the block, already reported
    /// (`forward_consts::report_early_reads`): not reported again as not found.
    pub early_reads: Vec<Span>,
    /// The casts of an option tested for a nothing, which keep the option (`kept_casts`).
    pub kept_option_casts: Vec<expr::KeptCast>,
    /// The type assertion about to be checked is to a written `Promise<T>` without an error
    /// type, which a dynamic operand makes reject with `unknown` (`any_promise_cast`).
    pub open_promise_cast: bool,
    /// The conditional initializing a declaration (`const m = c ? ("a" as const) : …`), whose
    /// `as const` arms keep their literals (`ternary`).
    pub kept_arms: Option<Span>,
    /// That declaration is a `const`: arms that are plain string literals keep them too
    /// (`const m = c ? "a" : "b"` is `"a" | "b"`; a `let` widens to `string`, as in TypeScript).
    pub kept_plain_arms: bool,
    /// A conditional in a branch of another, whose expected type is only what the other branch is:
    /// it may have another (`expr/ternary.rs`).
    pub soft_cond: Option<Span>,
    /// A conditional returned from an async function, and the function's result: its branches are
    /// returned too (`FnCx::async_returned`).
    returned_cond: Option<(Span, TyId)>,
    /// Checking code under a condition that is `false` while compiling (`false && e`, `true ||
    /// e`, a branch of `false ? a : b` or `if (false)`; a package's `define`, `__DEV__: "false"`,
    /// makes one): it never runs, so what only its compiled code would refuse ("cannot tell")
    /// is not reported (dead_code.rs).
    pub dead: u32,
    /// Checking `e as const`: an object literal's properties keep widening literals
    /// (`widening_consts`), as TypeScript's const context does.
    pub in_as_const: bool,
    /// The generic call being checked gives a value of widening literals: its result is a type
    /// parameter inferred from one (`id(a)`; `widening_consts`).
    pub fresh_call: bool,
    /// The left operands of the `||` and `??` being checked, innermost last, and the type each
    /// checked to (`widening_consts`: `m ?? "z"` gives `"z"` only when `m` can be nullish).
    pub logical_lhs: Vec<Span>,
    pub logical_lhs_tys: rustc_hash::FxHashMap<Span, TyId>,
    /// The fixed parameters at a rest position the next `forwarding` passes (`fn_value_as_generic`).
    pub forwarding_items: std::cell::Cell<usize>,
    /// Calls of values held as `any` as function types (`expr::dynamic_fn_throws`).
    pub dyn_fn: expr::DynFnState,
    /// The next generic function value's call is `generic_as_generic`'s forwarding one.
    pub forward_unbounded: std::cell::Cell<bool>,
    /// The arguments of the call being checked that are functions with defaults, and their types
    /// with those left out (`expr/fn_bounds.rs`).
    pub open_fns: Vec<(Span, crate::hir::TyId)>,
    /// The operand of a type assertion: a narrowed `any` / `unknown` there reads as it is.
    pub dynamic_raw: Option<Span>,
    /// The trial checks of variables used before their declaration (`forward_trials`).
    pub forward: forward_trials::Trials,
    /// Locals declared from integer literals and their uses (`literal_locals`).
    pub literal: literal_locals::LiteralLocals,
    /// What gives a method's receiver, and the values before this one, their `f32`s (`number_reads`).
    pub f32_receiver: Vec<Span>,
    pub f32_beside: Vec<Span>,
    /// The uses of an `any` that remembers a type (`any_fallback`).
    pub any_uses: any_fallback::AnyUses,
    /// The `catch`es whose `return`s give a type only a later one tells (`late_returns`).
    pub late_returns: late_returns::LateReturns,
    pub(crate) flat: flat_uses::FlatBody,
    /// The span of the JSX element whose template may be its string (`expr/jsx/list_fold.rs`),
    /// and whether it was.
    pub jsx_list_fold: Option<Span>,
    pub jsx_list_folded: bool,
    /// A list is being checked for a fold: lists inside it are not tried (each try may check
    /// its rows twice).
    pub jsx_list_trial: bool,
    /// Calls of methods returning the polymorphic `this` on `this` (`expr/this_type.rs`): their
    /// result is `this` itself, which such a method may return.
    pub this_calls: rustc_hash::FxHashSet<Span>,
    /// Calls of methods that hand back their receiver (`expr/hand_back.rs`), by span: whether
    /// the block's value reads the receiver's place again (else a temporary holding it).
    pub handed_back: rustc_hash::FxHashMap<Span, bool>,
    /// `const r = this` (or a `this`-returning call on `this`): `r` is `this` itself, which a
    /// method returning `this` may return (`expr/this_type.rs`).
    pub this_aliases: rustc_hash::FxHashSet<hir::LocalId>,
    /// Arrows returning `this` (`expr/this_closures.rs`): their calls are `this`.
    pub this_closures: rustc_hash::FxHashSet<hir::DefId>,
    /// `o as this` checked to be `this` at run time (`expr/this_type.rs`), by span.
    pub this_asserted: rustc_hash::FxHashSet<Span>,
    /// `o as this` of another value, as written and not checked (`expr/this_type.rs`), by
    /// span, and the `const`s holding one: checked where the method returns them.
    pub this_cast_spans: rustc_hash::FxHashSet<Span>,
    pub this_cast_consts: rustc_hash::FxHashSet<hir::LocalId>,
    /// `this` cast to another type (`this as A`, `r as A` of such a `const`), by span: typed as
    /// the class, so not `this` (`expr/this_type.rs`).
    pub this_casts: rustc_hash::FxHashSet<Span>,
    /// The bindings a pattern declares under a default (`const [r = o] = [this]`), by span:
    /// typed with the default's type too, so not `this` (`expr/this_type.rs`).
    pub this_defaulted: rustc_hash::FxHashSet<Span>,
    /// The expression statement being checked, whose value is discarded (`expr_stmt`).
    pub discard_at: Option<Span>,
    /// `push` calls that give nothing, as before `push` gave its length: any in a function's
    /// inferred result, a branch of a `?:`, an element or value of a literal, an optional one
    /// where `void` is expected, an awaited one (`expr/push_rule.rs`).
    pub void_pushes: rustc_hash::FxHashSet<Span>,
    /// The member of a recursive closure group whose arrow is about to be checked: group,
    /// member and its definition.
    pub pending_member: Option<(usize, usize, DefId)>,
    /// Checking the body of an interface adapter's method (`expr/iface_adapt.rs`): an `unknown`
    /// converts to a typed value checked at run time, and a function value to another function
    /// type through an adapting arrow.
    pub adapting: bool,
    /// The spans of the arrays `pack_rest` builds of a call's rest arguments (`expr/spread_param.rs`).
    pub rest_packs: rustc_hash::FxHashSet<Span>,
    /// The late `const`s (by name span) whose reads in this body throw their `ReferenceError`
    /// (`throws::tdz_stops`).
    pub tdz_thrown: rustc_hash::FxHashSet<Span>,
    /// The span of the argument `console.log` is checking (`printed_expr`): an `l ?? d` that is
    /// all of it may give `d` of another type than `l` (`never_null::other_default`).
    pub printed_arg: Option<Span>,
    /// The `x ?? d` whose result is only tested (the left side of another `??`, a condition,
    /// `typeof`): it stays the choice of places the test sees an unset field through, and no code
    /// runs while it is read (`never_null.rs`).
    pub tested_nullish: Option<Span>,
}

impl<'a, 'm> FnCx<'a, 'm> {
    pub fn new(cx: &'a mut Ctx<'m>, module: usize, env: TyEnv, frame: Frame) -> Self {
        let any_uses = any_fallback::AnyUses::of(cx, module);
        FnCx {
            cx,
            module,
            env,
            bounds: vec![],
            constraints: vec![],
            fn_name: String::new(),
            undefined_args: vec![],
            value_context: FxHashMap::default(),
            owner: None,
            body_def: None,
            moves: Default::default(),
            handed_over: Default::default(),
            fractions: Default::default(),
            inside: Default::default(),
            asked_proxy: Default::default(),
            static_this: None,
            this_primitive: None,
            enclosing_locals: vec![],
            generic_arrow: false,
            this_fn_forwarding: vec![],
            program_valued_ifaces: vec![],
            asserted_fn: None,
            framed_cast: false,
            asserted_lit: None,
            early_reads: vec![],
            kept_option_casts: vec![],
            open_promise_cast: false,
            kept_arms: None,
            kept_plain_arms: false,
            soft_cond: None,
            returned_cond: None,
            dead: 0,
            in_as_const: false,
            fresh_call: false,
            logical_lhs: vec![],
            logical_lhs_tys: Default::default(),
            forwarding_items: Default::default(),
            dyn_fn: Default::default(),
            forward_unbounded: Default::default(),
            dynamic_raw: None,
            forward: Default::default(),
            f: frame,
            outer: vec![],
            std_callback: None,
            executor_params: Default::default(),
            any_callback: None,
            instance_args: Default::default(),
            promise_callback: false,
            literal_slot: None,
            method_this: None,
            receiver_copy: false,
            call_temps: vec![],
            array_form_trial: None,
            defining: false,
            held_recheck: Vec::new(),
            callee_effects: None,
            void_task: None,
            open_executor: None,
            packed_rest: None,
            rest_entry: None,
            wrap_entry: None,
            entry_made: false,
            method_hide: None,
            task_callback: None,
            member_choices: FxHashMap::default(),
            wrapper_calls: FxHashMap::default(),
            dropped_promise: None,
            memo_trials: 0,
            object_trial: None,
            null_set: vec![],
            null_flags: false,
            null_ok: vec![],
            null_kept_by_and: false,
            null_flag_read: false,
            trial_answers: FxHashMap::default(),
            untold_calls: FxHashMap::default(),
            trial_closures: FxHashMap::default(),
            arrow_trials: FxHashMap::default(),
            tuple_trials: FxHashMap::default(),
            concat_choices: FxHashMap::default(),
            concat_depth: 0,
            concat_trials: 0,
            concat_marks: Default::default(),
            catch_choices: FxHashMap::default(),
            rethrow_types: FxHashMap::default(),
            rethrow_spans: Default::default(),
            key_uses: Default::default(),
            key_body: Default::default(),
            proxy_field_spans: Default::default(),
            object_elems: Default::default(),
            arrow_scans: Default::default(),
            detached: false,
            immediate_hint: None,
            collect_iterable_args: false,
            guard_async_defaults: false,
            awaited_call: None,
            split_await: None,
            weak_key_args: false,
            species_ctor: false,
            asserted_target: false,
            known_keys: vec![],
            system_args: false,
            c_args: expr::CCall::No,
            c_handle_arg: None,
            proxy_keys_inner: false,
            typed_proxy_branch: false,
            literal_view: false,
            rest_taken: vec![],
            fieldless_source: None,
            spread_base: None,
            making_rest: false,
            unsafe_depth: 0,
            explicit_type_spans: None,
            signature_result_hint: None,
            signature_unfixed: vec![],
            overload_any: Default::default(),
            in_signature_call: false,
            optional_slots: vec![],
            refused_reads: vec![],
            raw_read: None,
            widened_loops: Default::default(),
            asks_exits: false,
            loop_exits: None,
            checked_alone: Default::default(),
            chain_nothing: false,
            index_reads: Default::default(),
            test_span: None,
            chain_span: None,
            flow_spans: vec![],
            link_span: None,
            cast_member_test: None,
            cast_member_numbers: vec![],
            cast_literal_reads: vec![],
            payload_spans: vec![],
            shared_receivers: vec![],
            as_is_spans: vec![],
            field_test: None,
            field_retag: false,
            view_receiver: false,
            open_fns: vec![],
            literal: Default::default(),
            f32_receiver: vec![],
            f32_beside: vec![],
            any_uses,
            late_returns: Default::default(),
            flat: Default::default(),
            jsx_list_fold: None,
            jsx_list_folded: false,
            jsx_list_trial: false,
            this_calls: Default::default(),
            handed_back: Default::default(),
            this_aliases: Default::default(),
            this_closures: Default::default(),
            this_asserted: Default::default(),
            this_cast_spans: Default::default(),
            this_cast_consts: Default::default(),
            this_casts: Default::default(),
            this_defaulted: Default::default(),
            discard_at: None,
            void_pushes: Default::default(),
            pending_member: None,
            adapting: false,
            rest_packs: Default::default(),
            tdz_thrown: Default::default(),
            printed_arg: None,
            tested_nullish: None,
        }
    }
}
