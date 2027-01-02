//! The per-function checking state ([`Frame`]): what one function or closure body being checked
//! knows (its locals, scopes, loops, captures, result type and the bookkeeping of its returns,
//! `await`s and `finally` blocks). Closures push a new frame; the enclosing one is saved.

use super::*;

/// Per-function checking state; closures push a new frame (the enclosing one is saved).
#[derive(Clone)]
pub(crate) struct Frame {
    pub kind: FnKind,
    /// The CPU extension this function is gated on (`@targetFeature`, `body::gated`): it
    /// may call the gated functions of that target. A closure's frame starts without it.
    pub target: Option<crate::hir::CpuTargets>,
    /// The checks of CPU extensions that hold where the code being checked runs: the `then`
    /// branches of the `if (Avx2.isSupported() && Bmi2.isSupported())` being checked, innermost
    /// last.
    pub cpu_guards: Vec<crate::hir::CpuTargets>,
    /// The `typeIs<A, B>()` tests that hold where the code being checked runs: the `then`
    /// branches of `if (typeIs<A, B>())` (`body::type_guards`), innermost last.
    pub type_guards: Vec<(TyId, TyId)>,
    pub locals: Vec<LocalDef>,
    /// The `const`s initialized with an arrow (`expr/literal_this.rs` `stored_value`).
    pub arrow_consts: rustc_hash::FxHashSet<LocalId>,
    /// Its `const`s whose type is the one written for their value (`body::written_values`),
    /// with where that is.
    pub written_consts: rustc_hash::FxHashMap<LocalId, Vec<velt_common::Span>>,
    /// The `let`s declared without a value (`let x;`): read before an assignment they are
    /// unassigned (`crate::moves`), which a `catch` of a `TypeError` may reach (`expr::catch_any`).
    pub unset_lets: rustc_hash::FxHashSet<LocalId>,
    pub kinds: Vec<LocalKind>,
    pub scopes: Vec<Scope>,
    pub loops: Vec<LoopCx>,
    /// Loops and `switch`es entered so far (numbers synthesized labels).
    pub loop_count: u32,
    /// The next loop's `LoopCx::turns`.
    pub next_turns: Option<super::loop_facts::Turns>,
    /// Declared/expected return type; `None` while it is inferred from the body's `return`s
    /// (recorded in `returns`).
    pub ret: Option<TyId>,
    /// While `ret` is inferred: the shape the context expects of it, still unknown in parts
    /// (a tuple with a spread of a type parameter a call is inferring, `[X, ...?]`, #943), which
    /// a returned array literal is checked against.
    pub ret_shape: Option<TyId>,
    /// The result type the context gives a closure but for what functions in it throw: what a returned
    /// arrow takes its parameters from (`expr::closure_sig::result_shape`).
    pub ret_of_arrows: Option<TyId>,
    /// Where a closure's result goes (`returns::ReturnSite`).
    pub return_site: returns::ReturnSite,
    pub returns: returns::Returns,
    pub captures: Vec<CaptureCx>,
    pub escaping: bool,
    /// An arrow function whose `void` result comes from the expected function type, not from an
    /// annotation: as in TypeScript, the value its body or a `return` gives is evaluated and
    /// dropped (`(s: string) => void` takes `(s) => out.push(s)` whatever `push` returns).
    pub discards_value: bool,
    /// Is what it returns written to an output (`expr/jsx/write_fn.rs`)?
    pub jsx_out: expr::jsx::Writes,
    /// The body has a `return` statement of its own.
    pub has_return: bool,
    /// An arrow without a written result type asserted to a function type (`(() => …) as F`):
    /// a returned `any` / `unknown` converts to the result, checked (`returns::returned`).
    pub asserted_ret: bool,
    /// An arrow whose result type nothing expected fills (no function type is expected, or it
    /// is a promise callback): an end never reached and no `return` give `never`, as in
    /// TypeScript. Inferred for a type argument (`xs.map((x) => { throw e; })`) it stays `void`.
    pub never_end: bool,
    /// An arrow without a written result type whose context expects a result that never
    /// arrives (`never`, an `async` one's `Promise<never>`): its result is inferred from its
    /// body instead, `never` (`Promise<never>`) only when its end is never reached (#4357).
    pub never_ctx: bool,
    /// A `never` expression statement TypeScript doesn't take as ending its path: a call through
    /// a value (`const fail = (): never => …`, no written type on `fail`; conservatively also one
    /// with a written type) or a parenthesized one (`(fail());`). An `async` arrow with one isn't
    /// inferred `Promise<never>` (#4382).
    pub loose_never_call: bool,
    /// Body of an `async` function / arrow: `await` is allowed.
    pub is_async: bool,
    /// The program's top-level statements (the root file's generated `async main`): its
    /// `await`s tell the executor where they wait (`expr/top_level_await.rs`); the top-level
    /// `await`s whose operand is being checked (innermost last).
    pub top_level: bool,
    pub top_level_outer: Vec<Span>,
    /// Body of a generator: the type of the values it yields (`yield` is allowed).
    pub yield_ty: Option<TyId>,
    /// Body of a generator whose yield type is inferred: what its `yield`s give so far
    /// (`yield_infer`).
    pub infer_yields: Option<super::yield_infer::Yields>,
    /// Body of a `Generator<T, E, N>`: `N`, the type of a `yield`'s value (`None`: it has
    /// none).
    pub next_ty: Option<TyId>,
    /// A forwarding `get` trap: its target and key parameters (`proxy_method_values.rs`), and its reads by it.
    pub trap_key: Option<(Span, Span)>,
    pub forward_reads: Vec<Span>,
    /// The `const`s that hold a class instance cast to another type, with the class
    /// (`expr/replaced_method.rs`).
    pub cast_instances: Vec<(LocalId, TyId)>,
    /// Nesting depth of the `try` blocks with a `catch` being checked: in a program that calls
    /// a generator's `throw()`, a `yield` in one may throw (`generators.rs`).
    pub catch_depth: u32,
    /// The `try` bodies with a `catch` being checked: what each assignment in them does to the
    /// narrowing of a variable declared outside them (`expr::catch_kept`).
    pub try_kept: Vec<super::expr::catch_kept::TryKept>,
    /// Body of a closure whose function type can take no `any` error (a comparator of a typed
    /// `sort`, a type written with a `throws` that names others): a call through `any` in it
    /// throws only to a `catch` in it (`throws::any_calls`). Not one stored as a function type
    /// written without `throws`, whose errors are inferred (`Ctx::infers_any_error`).
    pub any_calls_kept: bool,
    /// The innermost `try` with a `catch` is one whose calls through `any` throw nothing
    /// (`throws::any_call_fns`).
    pub any_try_off: bool,
    /// A call in that `try` throws nothing for that (`throws::any_missed`).
    pub any_off_seen: bool,
    /// Body of a closure whose error type is written or expected (not inferred): a proxy's
    /// errors from a call `o.m(args)` through `any` in it are not what it throws (`proxy.rs`,
    /// `proxy_errors_carried`).
    pub err_fixed: bool,
    /// The sites of the throw sources that only a call `o.m(args)` counted (its traps', `proxy.rs`
    /// `any_op`): a `catch` thrown nothing else also takes a `TypeError` (`proxy_call_catch_type`).
    pub proxy_call_srcs: Vec<Span>,
    /// Body of a closure whose function type can't take a trap's error (a `sort` comparator, a
    /// type written with a `throws` that names others): a typed proxy's field read in it throws
    /// its trap's error only to a `catch` in it (`proxy_field_src`). Not one stored as a function
    /// type written without `throws`, whose errors are inferred (`Ctx::infers_any_error`).
    pub proxy_kept: bool,
    /// Body of a closure whose `throws` clause leaves out the `TypeError` of a write a proxy's trap
    /// refuses: it throws that only to a `catch` in it (`expr::proxy_refusals`).
    pub refusals_kept: bool,
    /// Body of a closure whose function type allows no `ReferenceError` (a callback stored as
    /// `(x: T) => void`): a read of a `const` before its declaration ran stops the program
    /// there, as an uncaught error would, unless a `catch` in the body takes it (`late_consts`).
    pub tdz_kept: bool,
    /// Body of a named generator function expression: its name (not in scope there).
    pub fn_expr_name: Option<String>,
    /// Nesting depth of the `try` statements being checked, their `catch` and `finally` too, and of
    /// the loops that close what they iterate: a `return` in one leaves through more code.
    pub try_depth: u32,
    /// Nesting depth of the `finally` blocks being checked (`yield` is not allowed in them).
    pub finally_depth: u32,
    /// The promises this async function returns (`expr::tasks`, `async_returned`), awaited
    /// once the body's scopes are left (`wrap_adopted`; issue #1148).
    pub adopted: Vec<Adopted>,
    /// Class values pending as `const`s at the start of their blocks (`expr::ctor_locals`).
    pub class_lets: Vec<expr::ctor_locals::ClassLet>,
    /// The scopes of the statement lists being checked (`stmts_into`), outermost first.
    pub stmt_lists: Vec<usize>,
    /// Which of `adopted` was stored last (`i + 1`; `0` for none): every store writes it, so a
    /// `return p` cancelled by a `finally` (`continue`, `break`, another `return`) is not
    /// adopted, as in JS.
    pub adopt_which: Option<LocalId>,
    /// The `return` being checked stores a promise to adopt: it becomes that statement.
    pub adopt_stmt: bool,
    /// In a generator's `finally` block: the loop stack's length when it was entered (a
    /// `break`/`continue` there cannot target a loop outside it).
    pub finally_loops: Option<usize>,
    /// The span of the `yield*` whose loop is being built (`generators.rs`, `yield_star`): its
    /// close reports a `return` in the delegate's `finally` as this generator's own.
    pub delegate_at: Option<Span>,
    /// Spans (`lo`, `hi`) of the `yield`s about to be checked whose value is unused: those
    /// that are, or end, an expression statement (`generators.rs`, `stmt_yields`).
    pub stmt_yields: rustc_hash::FxHashSet<(u32, u32)>,
    /// See `FnInfo::soft_moves`.
    pub soft_moves: Vec<Span>,
    /// `using` variables passed to an async call (receiver or argument), not yet soft moves:
    /// only a directly awaited call may share one (`expr::tasks`, `using_share`).
    pub using_shares: Vec<(Span, LocalId)>,
    /// The `using` locals declared `await using`.
    pub await_using: rustc_hash::FxHashSet<LocalId>,
    /// The span of `m as C`, a downcast of a `using` local `m` that initializes a `const`
    /// (`stmt.rs` `using_alias`): the `const` is another name for `m`, which stays its own.
    pub using_alias: Option<Span>,
    /// The cleanup of a `using` local (`using.rs` `sync_using`): the span of the
    /// `x[Symbol.dispose]()` call its desugaring writes, which calls the hook as a method (its
    /// error goes to the enclosing code) and then drops `x` without it (`dispose_call.rs`).
    pub using_disposes: Vec<(Span, LocalId)>,
    /// The span of the `x[Symbol.dispose]()` call an `await using` cleanup of a class with both
    /// hooks writes after the async one (`using.rs` `async_then_drop`): the drop of `x` without
    /// its sync hook, which TS does not run (`dispose_call.rs`).
    pub using_drops: Vec<(Span, LocalId)>,
    /// The spans of the `try` statements of `using` desugarings: one whose body throws nothing
    /// gets no handler (`errors.rs` `try_stmt`).
    pub using_tries: Vec<Span>,
    /// The spans of the `finally` blocks that dispose of a `using` value (`using.rs`): in a
    /// generator they run nothing where it is closed or dropped (`generators.rs`).
    pub using_finallies: Vec<Span>,
    /// The places of the destructuring assignments being lowered, by the hidden name their
    /// pattern binds (`expr/assign_pattern.rs`), with their defaults: a pattern taking a
    /// generator held as `any` apart assigns each in its turn (`any_take.rs`).
    pub any_places:
        rustc_hash::FxHashMap<String, (velt_syntax::ast::Expr, Option<velt_syntax::ast::Expr>)>,
    /// The cleanups of `using` locals of an interface type (`expr/dispose_iface.rs`), and the
    /// calls of the method itself, for a value that is no instance of a class with the hook.
    pub iface_disposes: Vec<Span>,
    pub iface_dispose_calls: Vec<Span>,
    /// What follows the `[Symbol.asyncDispose]()` of an `await using` local of an interface type:
    /// an object whose class has the drop hook too is let go of without it.
    pub iface_drops: Vec<Span>,
    /// Checking the hook call of such a cleanup: `[Symbol.dispose]()` is called as a method.
    pub using_hook: bool,
    /// Marks of locals: [`READONLY`] for one declared with a read-only array or collection type,
    /// which the body may not write to (`readonly_arrays.rs`), [`NUMBER_RECORD`] for one declared
    /// with a number-keyed record type (`expr::number_records`).
    pub local_marks: FxHashMap<LocalId, u8>,
    /// What the position of an assignment used as a value expects (`assign_value`): a
    /// `new C()` assigned through `any` with `??=`, `||=` or `&&=` takes its type arguments from
    /// it (`dynamic_write`).
    pub assign_hint: Option<TyId>,
    /// Where this function reads an open record's key, with the record's value type `V`
    /// (`record_value_as`, `record_present`); also each read of a `trusted_locals` local.
    pub record_reads: FxHashMap<velt_common::Span, TyId>,
    /// Locals TypeScript types `V` that may hold `undefined`: one declared without a type from
    /// an open record's read (`const e = r[k]`), and a parameter whose `any` default may be
    /// `undefined` (#2666). Each read is a record read (`record_reads`) of this `V`.
    /// With `true`, one declared from a conditional (`lazy_reads`).
    pub trusted_locals: FxHashMap<LocalId, (TyId, bool)>,
    /// Conditionals with an arm that reads an open record (`c ? r[k] : d`), with the type
    /// TypeScript gives them, and each read of a local declared from one. They are a `T |
    /// undefined` to every rule that takes one, and a `T` where nothing else would do
    /// (`lazy_value_as`).
    pub lazy_reads: FxHashMap<velt_common::Span, TyId>,
    /// The reads by a key asserted from a string that may be none (`o[s as keyof T]`) which keep
    /// their `undefined`, and the reads of the locals declared from one (`key_locals`), with the
    /// key's type as it is shown: `record_reads` whose missing value throws a `TypeError`
    /// (`expr/key_casts.rs`).
    pub key_reads: FxHashMap<velt_common::Span, std::rc::Rc<str>>,
    pub key_locals: FxHashMap<LocalId, std::rc::Rc<str>>,
    /// The `throw`s of a check of Velt's own (`expr/key_casts.rs`), which no program writes.
    pub fault_throws: rustc_hash::FxHashSet<velt_common::Span>,
    /// The `const`s declared from an asserted key that hold the string, with the type it is
    /// asserted to where it is used as a key (`expr/key_consts.rs`).
    pub key_consts: FxHashMap<LocalId, std::rc::Rc<velt_syntax::ast::TypeExpr>>,
    /// Checking a compound assignment or an update (`x.a += 1`, `x.a++`), which reads its
    /// target before it writes it (`field_access`).
    pub update_target: bool,
    /// Checking the member an assignment writes (`field_access`).
    pub write_target: bool,
    /// The read-only local a method call written `(x as T).m()` may change (`T` not read-only;
    /// `readonly_arrays.rs`).
    pub readonly_exempt: Option<LocalId>,
    /// A method call written `(x as T).m()` with `T` read-only (`readonly_arrays.rs`).
    pub readonly_cast_recv: bool,
    /// `const el = document.body` (an initializer rooted at a browser global, or at another such
    /// local): a write to a member of it type-checks where it is `never` (`never_write.rs`).
    pub browser_locals: rustc_hash::FxHashSet<LocalId>,
    /// `const c = [2, "y"] as const` (literals of different types): its elements, which an
    /// array pattern taking `c` apart reads as the literal (`literal_patterns`).
    pub as_const_tuples: FxHashMap<LocalId, Vec<velt_syntax::ast::Expr>>,
    /// `const it = m.keys()` (`values()`, `entries()`, a set's) on a map that cannot change:
    /// what a loop over `it` walks directly (`for_map.rs`).
    pub held_iters: FxHashMap<LocalId, super::for_map_held::HeldIter>,
    /// The sources of loops that are the only readers of their held iterator
    /// (`for_map_held::loop_only_source`).
    pub loop_only_iters: rustc_hash::FxHashSet<velt_common::Span>,
    /// For editors: where the parameters are declared. What the body sees of one (its default filled in, an
    /// index as a number) may be a local of its own, declared at the same place.
    pub param_names: Vec<velt_common::Span>,
    /// `const f = (…) => …`: the closure each such local holds, whose parameter defaults a
    /// call `f(…)` fills in.
    pub closure_consts: rustc_hash::FxHashMap<LocalId, DefId>,
    /// The hidden local of a wrapper (`adapt_fn`, `callback::wrap`) holding a named function, with
    /// its type arguments: a call through it throws what a call of that function does, not what
    /// any function of its type may (`ThrowSrc::Indirect`, #3041).
    pub fn_consts: rustc_hash::FxHashMap<LocalId, (DefId, Vec<crate::hir::TyId>)>,
    /// `const g: G = id`: the named generic function each such local holds, instantiated where
    /// the local is used as a function of fixed types (`expr::generic_conversions`).
    pub named_fns: rustc_hash::FxHashMap<LocalId, DefId>,
    /// `const f = g`: the function (named or a closure) each such local holds, by way of the
    /// `const`s it was copied from (`expr::proxy_field_errors`).
    pub fn_values: rustc_hash::FxHashMap<LocalId, DefId>,
    /// The property writes after the declaration being checked, which a cast of a function to
    /// a callable object type there takes as members (`expr::callables`, #921).
    pub callable_writes: Option<expr::PendingWrites>,
    /// Variables made functions with properties by `Object.assign(f, { … })`, with the call's
    /// span (`expr::callables`).
    pub assign_targets: Vec<(LocalId, Span)>,
    /// Variables a generic `Object.assign(t, …)` copies into a new object (`deferred_assign`),
    /// with the call's span: any other use of them in the function is reported.
    pub assign_copied: Vec<(LocalId, Span)>,
    /// Locals declared with a method read as a value (`const f = o.m`): a call that passes
    /// them another `this` is not supported yet (`call_apply`).
    pub method_values: rustc_hash::FxHashSet<LocalId>,
    /// `const` locals declared with a property read of a variable (`const f = (o as T).m`), with
    /// that variable: `f.call(o)` runs `f` on the object it keeps while nothing assigns `o`
    /// (`call_apply`).
    pub member_reads: rustc_hash::FxHashMap<LocalId, LocalId>,
    /// The member each of those read (`m` of `const f = o.m`).
    pub member_props: rustc_hash::FxHashMap<LocalId, String>,
    /// Throw sources of the enclosing `try` bodies (innermost last).
    pub tries: Vec<Vec<ThrowSrc>>,
    /// Each `catch` variable with the throw sources of its `try` body, and whether it is used only
    /// as `throw e`: rethrowing it then throws what they throw (`expr::errors`).
    pub caught: Vec<(LocalId, Vec<ThrowSrc>, bool)>,
    /// The variables of plain `catch (e)` clauses where a caught error is an `Error`
    /// (`expr/thrown_values.rs`).
    pub plain_catch: Vec<LocalId>,
    /// Where the variables are declared that hold a thrown value as an `any` or `unknown` and are never
    /// assigned: a `catch`'s, a rejection handler's parameter.
    pub value_catch: Vec<Span>,
    /// Where a plain `catch` variable is read that a test for a generic class made an `any`.
    pub generic_tested: rustc_hash::FxHashSet<Span>,
    /// Those among them that are read but that nothing tests: `throw e` throws all of them on too
    /// (`expr::errors::untested`).
    pub untested: Vec<LocalId>,
    /// Where the errors that come with the values of `const` locals declared without a type come
    /// from (`throws::value_origins`).
    pub origins: Vec<(LocalId, crate::throws::Origins)>,
    /// The `catch` variables that are an `any`, in a program whose calls through `any` throw
    /// (`throws::any_calls`): without those the variable may have a type its uses rely on.
    pub any_caught: Vec<LocalId>,
    /// The `catch` variables whose type holds a `TypeError` for the errors of Velt's own checks
    /// alone (`expr::catch_any`): thrown again, it is none of the function's errors.
    pub fault_catch: Vec<LocalId>,
    /// The temporaries of optional chains on an `any` (`o.m?.()`), with how a `TypeError`
    /// names the value each holds (`o.m`; dynamic_member.rs `callee_text`).
    pub chain_texts: Vec<(LocalId, String)>,
    /// The chains `v?.m()` of a `v` of type `JsonValue` itself, which is `null` for `?.` where it
    /// holds JSON's (`FnCx::json_chain_error`).
    pub json_chains: Vec<Span>,
    /// How many calls through `any` this function's user code has made so far (a `try` whose
    /// body makes one may catch Node's `TypeError`, `expr::catch_any`).
    pub any_calls: u32,
    /// How many writes of a frozen value's type this function's user code has made so far: each
    /// may raise Node's `TypeError`, a runtime fault outside the typed throw sets that a `catch`
    /// of the same function catches as it does a call through `any`'s (`expr::catch_any`).
    pub frozen_faults: u32,
    /// How many calls of `JSON.stringify` it made so far (`FnCx::call_throws`, #4372).
    pub json_calls: u32,
    /// Conversions out of a dynamic value that may fail with a `TypeError` (`AnyTo`), in user
    /// modules: a runtime fault a `catch` of the same function takes (#4712), as `frozen_faults`.
    pub cast_faults: u32,
    /// Calls of std's methods that may raise a `RangeError` (`expr::range_faults`), in the same way.
    pub range_faults: u32,
    /// How many members and elements were read or written through `any` (`catch_any`).
    pub any_reads: u32,
    /// How many names of a pair whose value may be none of its type were read (`kept_lists`): each
    /// may raise a `TypeError`, as a member read may (`catch_any`).
    pub pair_reads: u32,
    pub uncaught: Vec<ThrowSrc>,
    /// An `any` converted to an integer type here keeps its number or stops, as a write through
    /// `any` does, instead of cutting it: set while the arguments of a `new` through `any` are
    /// checked (`expr/ctor_any.rs`). A parameter's default is checked in a frame of its own.
    pub keep_ints: bool,
    /// `super(...)` is allowed here: a root-level statement of a constructor that is the call
    /// itself, before any other `super(...)` (`stmt` sets it; the call takes it).
    pub super_ok: bool,
    pub super_called: bool,
    /// The `super(...);` statements of a derived constructor that may call the base
    /// constructor: root-level ones, and those in `if` / `else` branches that each call it
    /// once (`ctor::super_sites`).
    pub super_sites: Vec<Span>,
    /// A constructor's `this.f ??= v` / `||=` targets that run before anything may assign `f`,
    /// checked as `this.f = v` (`ctor_first_write`), and all of them: target and field.
    pub first_writes: Vec<Span>,
    pub logical_targets: Vec<(Span, String, bool)>,
    /// The target whose logical assignment `ctor_logical` checks as written (no slot test).
    pub logical_plain: Option<Span>,
    /// `super(...);` statements in branches already reported as one error (`ctor`).
    pub super_silent: Vec<Span>,
    /// A derived class's constructor before its `super(...)` call: `this` and `super.x` are
    /// errors, as is `return` (`driver` sets it; the call clears it).
    pub before_super: bool,
    /// How many statements enclose the one being checked (1 at the body's root).
    pub stmt_depth: u32,
    /// Field paths that conditions narrow (`field_narrow`).
    pub field_tokens: Vec<field_narrow::FieldToken>,
    /// Variables declared as a union that reduces an enum (`x: Kind | string`), with the enums:
    /// one assigned a `Kind` reads as that until the next assignment (`expr::enum_values`).
    pub enum_locals: FxHashMap<LocalId, Vec<TyId>>,
    /// The enum each value converted to its string or number had, by its span.
    pub enum_values: FxHashMap<Span, TyId>,
    /// Variables only a predicate (`isKind(x)`) said to hold an enum's member, which may take more
    /// than its type says: read as the string they are, and converted where the enum is wanted.
    pub enum_claimed: rustc_hash::FxHashSet<LocalId>,
    /// Module variables that conditions narrow (`global_narrow`).
    pub global_tokens: Vec<global_narrow::GlobalToken>,
    /// `const`s bound by reference (`const_borrow`).
    pub const_refs: rustc_hash::FxHashSet<LocalId>,
    /// Tokens of field paths tested by `instanceof` that are not narrowed (a field on the path
    /// is not `readonly`), and the reads of them since (`field_narrow`, for error notes).
    pub mutable_tests: Vec<LocalId>,
    /// With whether the field is one of a module variable's (`global_narrow`).
    pub unnarrowed_reads: Vec<(Span, bool)>,
    /// Names of the variables that closures created in this function's body assign, with
    /// where (`closure_assigned`): they are not narrowed.
    pub closure_assigned: FxHashMap<String, Span>,
    /// What the body writes into the objects its variables name (`record_writes`), and the
    /// variable a record literal being checked initializes, with the literal's span.
    pub record_writes: FxHashMap<String, super::record_writes::RecordWrites>,
    pub literal_binding: Option<(String, Span)>,
    /// Untyped locals initialized from a narrowed module variable or field path: nullable,
    /// with a null check fact whose reads are checked (`checked_copies`).
    pub checked_copies: rustc_hash::FxHashSet<LocalId>,
    /// A new list is taken apart, whose missing elements are `undefined` (`missing_elements.rs`).
    pub missing_elements: bool,
    /// The names the body asks for being there (`missing_elements.rs`), once asked.
    pub asked_names: Option<rustc_hash::FxHashSet<String>>,
    /// The tokens of array elements that were tested and may be other elements now
    /// (`moved_elements`).
    pub moved_elements: rustc_hash::FxHashSet<LocalId>,
    /// What may have changed a tested place since its test (`expr::await_cleared`).
    pub tested: super::expr::await_cleared::Tested,
    /// The tokens of paths tested through an assertion (`x!.kind`): what the test left is only
    /// asked for where that is needed, as a value that `!` gives has the declared type
    /// (`cast_narrowed`).
    pub asserted_paths: rustc_hash::FxHashSet<LocalId>,
    /// The tokens of paths that a write through a temporary narrowed (`x.a.b ??= v`,
    /// `expr/logical_write.rs`): read as after a cast, and as they are too in an inferred result
    /// (`cast_narrowed::given_as_is`) and in a pattern that binds them whole. With when
    /// they were written. Also the variables that are copies of one.
    pub written_paths: rustc_hash::FxHashMap<LocalId, super::expr::path_clears::At>,
    /// What may have cleared them since.
    pub clears: super::expr::path_clears::PathClears,
    /// The reads that give the value of a `return` whose type is the inferred result
    /// (`cast_narrowed::given_as_is`) and calls forwarded by arrows (`forwarded_result`).
    pub result_spans: Vec<Span>,
    /// The tokens of tested paths of a nullable type: where tests ruled out every member, the
    /// `null` or `undefined` is left (`exhausted_union_local`).
    pub nullable_paths: rustc_hash::FxHashSet<LocalId>,
    /// The checked copies of elements, which are read as what the test left unless they are used
    /// as they are (`moved_elements`).
    pub element_copies: rustc_hash::FxHashSet<LocalId>,
    /// Where the last test (or assignment) of each field path token is.
    pub token_tests: rustc_hash::FxHashMap<LocalId, u32>,
    /// Variables a cast to `T | undefined` initialized that a test told apart from `undefined`,
    /// which a `null` passes (`expr::cast_null`).
    pub null_kept: rustc_hash::FxHashSet<LocalId>,
    /// Where this function's own code last assigns each variable (`assign_ends`): closures
    /// created before that do not see the variable's narrowing.
    pub assign_ends: FxHashMap<String, super::assign_ends::Assigns>,
    /// Where variables hold an `s[i]` of a string, `""` where it is past the end
    /// (`expr/str_index.rs`).
    pub index_reads: FxHashMap<LocalId, Vec<super::expr::index_locals::Held>>,
    /// The variables that hold a group of a match, each with the hidden one that says whether it is
    /// missing (`expr/group_locals.rs`).
    pub group_flags: FxHashMap<LocalId, super::expr::group_locals::Flag>,
    /// Which groups may be missing in the matches of the variables declared at each place, and of the
    /// regexes they hold (`expr/group_misses.rs`).
    pub misses: FxHashMap<velt_common::Span, super::expr::group_misses::Misses>,
    /// The compiler's variables that hold a number made of standard library integers, or nothing
    /// (`expr/std_ints.rs`).
    pub std_int_temps: FxHashMap<LocalId, super::expr::std_ints::StdInts>,
    /// In a method returning `this`, the names its body assigns something other than `this`
    /// (`assigned::assigned_but_this`): a `let` of `this` not among them holds `this`.
    pub assigned_but_this: Option<rustc_hash::FxHashSet<String>>,
    /// There, the names it uses only as the value of array patterns (`this_patterns`), and the
    /// `const` arrays of `this` among them, with their lengths.
    pub destructured_only: rustc_hash::FxHashSet<String>,
    pub this_arrays: FxHashMap<LocalId, usize>,
    /// A callback of the JS API returning a number: an integer it returns converts
    /// (`returns::returned`).
    pub int_returns_number: bool,
    /// A predicate of the JS API (`filter`, `find`, `some`, ...) without a declared result
    /// type: what it returns is tested for truthiness, as JS does (`returns::returned`).
    pub truthy_returns: bool,
    /// A proxy's trap (or the wrapper of one) whose result typed `any` is tested for truthiness
    /// (`expr/proxy_refusals.rs` `note_answer`).
    pub truthy_any: bool,
    /// The traps written in this body whose answer is one (`note_answer`), by span.
    pub trap_answers: rustc_hash::FxHashSet<Span>,
    /// `const k = "a"` without a type: the literal each such local holds, which a `case k:`
    /// selects like the literal itself (TypeScript gives the constant the literal type).
    pub const_lits: FxHashMap<LocalId, velt_syntax::ast::SignedLit>,
    /// `const a = c ? "x" : "y"`: constants of widening literal types (`widening_consts`).
    pub widening_consts: rustc_hash::FxHashSet<LocalId>,
    /// An arrow's expression body gives a value of widening literal types (1), or a function
    /// whose calls give one (2 and up; `widening_consts::FnCx::fresh_depth`).
    pub widening_result: u8,
    /// `const f = () => a` of such an arrow, by depth: a call `f()` gives widening literals too.
    pub widening_fn_locals: FxHashMap<LocalId, u8>,
    /// Generated code's `const` locals initialized by an object or struct literal (also
    /// `__construct<T>(…)`): values it is building, whose readonly fields it may set.
    pub built_locals: rustc_hash::FxHashSet<LocalId>,
    /// `const re = /…/` (or `new RegExp` of literals, or another such local): the number of
    /// capturing groups and the flags of the regex each such local holds (`regex_args`).
    pub regex_consts: FxHashMap<LocalId, (usize, String)>,
    /// `const re = new C(…)` (a regex literal is `new RegExp(…)`): the class `C` of the value
    /// each such local holds, exactly, which no class below it can be (regex_overrides.rs).
    pub new_consts: FxHashMap<LocalId, TyId>,
    /// `let x;` without a type or initializer, not assigned yet: where each is declared. The
    /// first assignment gives it its type (`untyped_let`).
    pub untyped_lets: FxHashMap<LocalId, Span>,
    /// `let x: T;` without an initializer that a closure assigns (`closure_assigned`): held as
    /// a `T | undefined` that starts `undefined`, and read through a check
    /// ([`FnCx::late_let_read`]).
    pub late_lets: rustc_hash::FxHashSet<LocalId>,
    /// The parameters declared `never`, held as `any` (`never_params`).
    pub never_params: rustc_hash::FxHashSet<LocalId>,
    /// Where the arguments of the call being checked read one of them (`never_params`).
    pub never_args: Vec<velt_common::Span>,
    /// For a `const` of an `x || a` (`x: T`, `a: any`), the local holding its value as a `T`,
    /// `null` when it is none, and the one holding that other value (any_cases.rs).
    pub typed_cases: rustc_hash::FxHashMap<LocalId, (LocalId, LocalId)>,
    /// `const { value, done } = r` of a union discriminated by the `bool` field `done`
    /// (`IteratorResult<T>`): per `done` binding, the other bindings of the pattern that are not
    /// null when `done` holds the given value (`property_pattern.rs`, issue #1114).
    pub destructured_discriminants: FxHashMap<LocalId, Vec<(bool, LocalId)>>,
    /// Calls of type predicates (`isFoo(x)`) whose conditions narrow a local: by the call's
    /// span (`lo`, `hi`), the local and the facts it establishes when the call returns `true`
    /// and `false`. The call checks them at run time (`predicates::predicate_checked`).
    pub checked_predicates: FxHashMap<(u32, u32), predicates::CheckedPredicate>,
    /// `const isFile = (e: Entry): e is File => …`: the type and the parameter of each such
    /// local's predicate, and of those an object holds, by property (`guard_consts`).
    pub guard_consts: FxHashMap<(LocalId, String), (TyId, usize)>,
    /// Recursive closure groups declared in this frame, or the one whose member it checks
    /// (`closure_group`).
    pub groups: closure_group::GroupFrame,
    /// `const`s used by closures in their own initializer (`late_consts`).
    pub late: late_consts::LateFrame,
}

impl Frame {
    pub fn new(kind: FnKind, ret: Option<TyId>) -> Self {
        Frame {
            trap_key: None,
            forward_reads: vec![],
            cast_instances: vec![],
            kind,
            target: None,
            cpu_guards: vec![],
            type_guards: vec![],
            locals: vec![],
            arrow_consts: Default::default(),
            written_consts: Default::default(),
            unset_lets: Default::default(),
            kinds: vec![],
            scopes: vec![Scope::default()],
            loops: vec![],
            loop_count: 0,
            next_turns: None,
            ret,
            ret_shape: None,
            ret_of_arrows: None,
            return_site: Default::default(),
            returns: Default::default(),
            captures: vec![],
            escaping: false,
            discards_value: false,
            jsx_out: Default::default(),
            has_return: false,
            asserted_ret: false,
            never_end: false,
            never_ctx: false,
            loose_never_call: false,
            is_async: false,
            top_level: false,
            top_level_outer: vec![],
            yield_ty: None,
            infer_yields: None,
            next_ty: None,
            catch_depth: 0,
            try_depth: 0,
            try_kept: vec![],
            any_calls_kept: false,
            any_try_off: false,
            any_off_seen: false,
            err_fixed: false,
            proxy_call_srcs: vec![],
            proxy_kept: false,
            refusals_kept: false,
            tdz_kept: false,
            fn_expr_name: None,
            finally_depth: 0,
            adopted: vec![],
            class_lets: vec![],
            stmt_lists: vec![],
            adopt_which: None,
            adopt_stmt: false,
            finally_loops: None,
            delegate_at: None,
            stmt_yields: Default::default(),
            soft_moves: vec![],
            using_shares: vec![],
            await_using: Default::default(),
            using_alias: None,
            using_disposes: vec![],
            using_drops: vec![],
            iface_disposes: vec![],
            iface_dispose_calls: vec![],
            iface_drops: vec![],
            using_hook: false,
            using_tries: vec![],
            using_finallies: vec![],
            any_places: Default::default(),
            local_marks: Default::default(),
            assign_hint: None,
            record_reads: Default::default(),
            trusted_locals: Default::default(),
            lazy_reads: Default::default(),
            key_reads: Default::default(),
            key_locals: Default::default(),
            fault_throws: Default::default(),
            key_consts: Default::default(),
            update_target: false,
            write_target: false,
            readonly_exempt: None,
            readonly_cast_recv: false,
            browser_locals: Default::default(),
            as_const_tuples: Default::default(),
            held_iters: Default::default(),
            loop_only_iters: Default::default(),
            closure_consts: Default::default(),
            param_names: vec![],
            fn_consts: Default::default(),
            named_fns: Default::default(),
            fn_values: Default::default(),
            callable_writes: None,
            assign_targets: vec![],
            assign_copied: vec![],
            method_values: Default::default(),
            member_reads: Default::default(),
            member_props: Default::default(),
            tries: vec![],
            caught: vec![],
            untested: vec![],
            origins: vec![],
            any_caught: vec![],
            fault_catch: vec![],
            plain_catch: vec![],
            value_catch: vec![],
            generic_tested: Default::default(),
            chain_texts: vec![],
            json_chains: vec![],
            any_calls: 0,
            frozen_faults: 0,
            json_calls: 0,
            cast_faults: 0,
            range_faults: 0,
            any_reads: 0,
            pair_reads: 0,
            uncaught: vec![],
            keep_ints: false,
            super_ok: false,
            super_called: false,
            super_sites: vec![],
            first_writes: vec![],
            logical_targets: vec![],
            logical_plain: None,
            super_silent: vec![],
            before_super: false,
            stmt_depth: 0,
            field_tokens: vec![],
            enum_locals: FxHashMap::default(),
            enum_values: FxHashMap::default(),
            enum_claimed: rustc_hash::FxHashSet::default(),
            global_tokens: vec![],
            const_refs: Default::default(),
            mutable_tests: vec![],
            unnarrowed_reads: vec![],
            closure_assigned: FxHashMap::default(),
            record_writes: FxHashMap::default(),
            literal_binding: None,
            checked_copies: Default::default(),
            missing_elements: false,
            asked_names: None,
            moved_elements: Default::default(),
            tested: Default::default(),
            asserted_paths: Default::default(),
            written_paths: Default::default(),
            clears: Default::default(),
            result_spans: vec![],
            nullable_paths: Default::default(),
            element_copies: Default::default(),
            token_tests: Default::default(),
            null_kept: Default::default(),
            assign_ends: FxHashMap::default(),
            index_reads: Default::default(),
            group_flags: Default::default(),
            misses: Default::default(),
            std_int_temps: Default::default(),
            assigned_but_this: None,
            destructured_only: Default::default(),
            this_arrays: FxHashMap::default(),
            int_returns_number: false,
            checked_predicates: FxHashMap::default(),
            guard_consts: FxHashMap::default(),
            truthy_returns: false,
            truthy_any: false,
            trap_answers: Default::default(),
            const_lits: FxHashMap::default(),
            widening_consts: Default::default(),
            widening_result: 0,
            widening_fn_locals: Default::default(),
            built_locals: Default::default(),
            regex_consts: FxHashMap::default(),
            new_consts: FxHashMap::default(),
            untyped_lets: FxHashMap::default(),
            late_lets: Default::default(),
            never_params: Default::default(),
            never_args: vec![],
            typed_cases: Default::default(),
            destructured_discriminants: FxHashMap::default(),
            groups: Default::default(),
            late: Default::default(),
        }
    }
}
