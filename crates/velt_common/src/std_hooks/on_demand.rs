//! The hooks and hook modules sema loads or checks only once a program needs them (split from
//! `std_hooks` for size).

/// Lowered hooks that sema checks only once the program's own code converts a value that may hold
/// a float to text (`velt_sema` `lazy_std`), by their entries' names: std's float printing
/// (velt/lang/number/format, `shortest`, the table of powers of ten) inline at the program's
/// conversions. Lowering calls `number_text` / `number_push` where one is unchecked, which sema
/// checks where live code has a `TextFloat` construct ([`crate::hook_demand`]) and which reach
/// that printing by role (`number_shortest`, prebuilt).
pub const ON_DEMAND_FLOAT: &[&str] = &["float_text", "float_push"];

/// Lowered hooks with a fallback that sema checks where live code has one of their `constructs`,
/// by their entries' names: the shapes std/lang/hooks/inspect.velt writes for every type, which
/// lowering writes with its own glue where one is unchecked (the array's only once an array type
/// is live), an error's (std/lang/hooks/inspect_error.velt, checked only where a printed value may
/// hold one), and the cycle tracking of std/lang/hooks/inspect_cycles.velt, checked only where a
/// live type can hold itself (velt_sema `lazy_std` `live_constructs.rs`).
pub const INSPECT_SHAPES: &[&str] = &[
    "open_plain",
    "inspect_array",
    "open_object",
    "inspect_begin",
    "inspect_end",
    "inspect_save",
    "inspect_restore",
    "inspect_enter",
    "inspect_leave",
    "inspect_circular",
    "inspect_error_head",
    "inspect_error_has_cause",
    "inspect_error_cause",
    "inspect_error_hidden",
    "inspect_layout",
    "inspect_atom",
    "inspect_error_atom",
    "inspect_atoms_save",
    "inspect_atoms_restore",
];

/// The class holding the state of `console.log`'s line breaking, by its qualified name
/// (std/lang/hooks/inspect_layout_container.velt, read with [`ON_DEMAND_MODULES`]'
/// `inspect_layout`). Its objects never reach a dynamic value, and a program with std read up
/// front has the class whether it prints a container or not: sema leaves it out of a dispatch
/// over the classes a dynamic value may hold, and lowering numbers it after the other classes.
pub const INSPECT_LAYOUT_STATE: &str = "std/lang/hooks/inspect_layout_container::Layout";

/// The class of the properties `Object.defineProperty` added to one object
/// (std/lang/hooks/added_props.velt, read with [`ON_DEMAND_MODULES`]' `added_props`). Its objects
/// live in std's weak map and never reach a dynamic value, and a program with std read up front
/// has the class whether it adds properties or not: sema leaves it out of a dispatch over the
/// classes a dynamic value may hold (#2554).
pub const ADDED_PROPS_ENTRY: &str = "std/lang/hooks/added_props::Added";

/// The descriptor `Object.defineProperty` of a function value hands to the function's table of
/// properties (std/lang/hooks/fn_props_define.velt, imported by [`ON_DEMAND_MODULES`]'
/// `added_props` and `fn_props`). Std passes it through `any` only from `addedDefine` to
/// `fnPropSet`, which takes it, so no program reads one; and a program with std read up front has
/// the class whether it defines properties or not: sema leaves it out of a dispatch over the
/// classes a dynamic value may hold, as [`ADDED_PROPS_ENTRY`].
pub const FN_PROP_DEFINE: &str = "std/lang/hooks/fn_props_define::FnPropDefine";

/// The walk of a `for...of` through `any` (`any_walk`). It lives in the loop's own local and never
/// reaches a dynamic value, and a program with such a loop has the class only once that loop is
/// checked: listed in a dispatch over the classes a dynamic value may hold, it would make the
/// dispatch depend on whether the loop or the dispatch was checked first.
pub const ANY_WALK: &str = "std/lang/hooks/any_walk::AnyWalk";

/// The lock of a snapshot of module state while it is made (`sched_isolate`): held in the locals of its
/// functions alone. A dispatch over the classes a dynamic value may hold leaves it out, as
/// [`ANY_WALK`]: the executor's modules may be loaded before the dispatch is checked or after it.
pub const ISOLATE_MAKING: &str = "std/lang/hooks/sched_isolate::Making";

/// The std modules of hooks no program needs by default: not loaded with the prelude. Sema demands
/// each when it finds the hook needed, during the check (#2161 (a1): `velt_sema` `std_load`), so
/// each follows the rule of `velt_loader::std_index`. `VELT_EAGER_STD=1` loads them all up front,
/// in this order. A check given no load callback adds none of them: those its program did not load
/// stay out, and their hooks are not checked (`velt_sema::ide::check_for_ide`).
pub const ON_DEMAND_MODULES: &[&str] = &[
    "std/lang/hooks/number_text",
    "std/lang/hooks/number_write",
    "std/lang/hooks/number_float",
    "std/lang/hooks/any_record",
    // A panic's message in parts, on WebAssembly (lazy_std/panic_parts.rs).
    "std/lang/hooks/panic_parts",
    // Built-in methods of an `any` and views of one as an array (lazy_std/live_dynamic.rs).
    "std/lang/hooks/any_array_methods",
    "std/lang/hooks/any_array_more",
    "std/lang/hooks/any_methods",
    "std/lang/hooks/any_string_patterns",
    "std/lang/hooks/array_view",
    "std/lang/hooks/array_view_bytes",
    "std/lang/hooks/array_view_sort",
    // `{ ...r }` of a record that may give `r` itself (#379), demanded by sema for such a
    // literal. Its variant for a program that can define properties on records
    // (lang/record/spread_defined) is demanded only where those are loaded, and is not here.
    "std/lang/record/spread",
    // A conversion from `any` that builds an object from members (#2422): the memo of what it
    // built, and the stack check behind its depth, demanded by the glue of an `any`
    // (`Construct::Dynamic`).
    "std/lang/hooks/any_memo",
    "std/lang/hooks/stack",
    // `then`, `catch` and `finally` of a promise held as `any` (#924 step 2), demanded by sema.
    "std/lang/hooks/any_promise",
    "std/lang/hooks/unwind",
    "std/lang/hooks/inspect",
    "std/lang/hooks/inspect_cycles",
    // An error as Node prints it (#4598), where live code prints a value that may hold one.
    "std/lang/hooks/inspect_error",
    // `console.log`'s line breaking (#3508), where a value that isn't scalar is printed.
    "std/lang/hooks/inspect_layout",
    "std/lang/hooks/inspect_layout_text",
    // A string quoted inside a container, by role from inspect.velt (prebuilt).
    "std/lang/hooks/inspect_quote",
    "std/lang/hooks/pow",
    "std/lang/hooks/pow_int",
    "std/lang/hooks/prebuilt_probe",
    "std/lang/hooks/number_digits",
    "std/lang/hooks/number_parse",
    // `Number(s)` of a string held as `any` (#2196), demanded by the glue of an `any`
    // (`Construct::DynamicNumber`).
    "std/lang/hooks/string_number",
    // Deep equality's cycle guard (#2196): `==` on what may be an aggregate
    // (`Construct::DeepEq`), and `deepEqual` / `toEqual` through std's generated code by role.
    "std/lang/hooks/deep_eq",
    // The order of strings (#2196): an ordering of what may be strings (`Construct::StrOrder`), and
    // the prelude's `compareTo` by role.
    "std/lang/hooks/str_order",
    // Tuple views (#3055), demanded where the program's code may make one
    // (`Construct::TupleView`).
    "std/lang/hooks/tuple_view",
    // A `number` stored into an integer array's element (#3182), demanded where sema finds one.
    "std/lang/hooks/int_store",
    // `Math` functions of `f32`s (#3375), demanded by sema for such a call.
    "std/lang/hooks/math_f32",
    "std/lang/hooks/math_f32_exp",
    "std/lang/hooks/math_f32_log",
    "std/lang/hooks/math_f32_trig",
    // `console.log(fmt, x)` with a format string known only as the program runs (#4542),
    // demanded by sema where it writes such a line.
    "std/lang/hooks/console_format_plan",
    "std/lang/hooks/console_format_value",
    "std/lang/hooks/console_format_scalars",
    "std/lang/hooks/console_format_typed",
    "std/lang/hooks/number_shortest",
    // std's writer on a native target (#2196), which std/lang/hooks/out_hooked.velt calls by role.
    "std/lang/hooks/out_native",
    // The blocks of module state (#2196 9c): a native program with module state.
    "std/lang/hooks/module_blocks",
    // The off-task hub of shared promises (#2196 J): a native program with a promise in live code.
    "std/lang/hooks/share_off",
    // The cycle collector (#3119) and its test at each `new`, demanded where live code has a
    // class on a cycle of class types (`Construct::Cycles`).
    "std/lang/hooks/cycles",
    "std/lang/hooks/cycles_due",
    // The weak core (#3145), demanded by a weak collection's intrinsic (`Construct::Weak`).
    "std/lang/hooks/weak",
    // The arguments kept for parameters declared `never` (#5414), demanded by a function with one.
    "std/lang/hooks/never_args",
    // The table of function properties (#2196), demanded by a write through `any`
    // (`Construct::FnProps`).
    "std/lang/hooks/fn_props",
    // The table of properties added to objects (#2554), demanded by sema's call for such an
    // `Object.defineProperty` (`Construct::AddedProps`).
    "std/lang/hooks/added_props",
    // The keys an object has that its type lacks (#5360), demanded where the program's code
    // converts an `any` to an object type (`Construct::ExtraKeys`).
    "std/lang/hooks/extra_keys",
    "std/lang/hooks/extra_inspect",
    // Those of an object spread into a record (`Construct::SpreadRecord`).
    "std/lang/hooks/extra_into",
    // The static members of a class held as `any` (#5478), demanded where the program uses such a
    // class as a plain value.
    "std/lang/hooks/class_statics",
    // What a spread gives a host element by names no type has (#6973), demanded by sema's call for one.
    "std/lang/hooks/attrs_spread",
    // The inline `Mutex` lock (#2196), demanded by a `Mutex`'s `with` (`Construct::Mutex`).
    "std/lang/hooks/mutex",
    // Its waiting, which mutex.velt calls by role, and its checked lock.
    "std/lang/hooks/mutex_slow",
    // The errors of a write to a frozen object (#2623), demanded by sema's test of the mark.
    "std/lang/hooks/frozen",
    // The `RangeError`s of std's methods as errors thrown (#4186), demanded by sema for a call in
    // a `try` whose `catch` may take one. Those of `take` and `drop` (`range_iter`) are not here,
    // as the methods' own module isn't: they load `IteratorHelper`, which a program without the
    // methods doesn't have. Nor are the `TypeError`s of a method's first argument (`any_args`),
    // which load `Set`: with std up front every program would have the class.
    "std/lang/hooks/any_range",
    "std/lang/hooks/range_array",
    "std/lang/hooks/range_date",
    "std/lang/hooks/range_fixed",
    "std/lang/hooks/range_number",
    "std/lang/hooks/range_text",
    // A program's own symbol as a key of an `any` without `Proxy` (#5353): a record's table of
    // symbol keys, demanded where sema writes such a key.
    "std/lang/hooks/any_sym",
    // `hasOwnProperty` and the rest of `Object.prototype` called through an `any` (#6581), demanded
    // by sema for such a call.
    "std/lang/hooks/any_own",
    // The transfer map (#3584), demanded by a construct that can start a transfer
    // (`Construct::Transfer`).
    "std/lang/hooks/transfer",
    // The report of closures two tasks would change (#7156), demanded with the transfer map.
    "std/lang/hooks/transfer_watch",
    // The many-threads walk past its budget (#2438), demanded with the transfer map.
    "std/lang/hooks/many_walk",
    // The table of live views (#2196), demanded by a construct that may make a view
    // (`Construct::View`).
    "std/lang/hooks/views",
    // The count of held `Mutex`es (#3467), demanded by a `with` in a `velt dev` build
    // (`Construct::MutexHeld`); the executor's module lock imports it too.
    "std/lang/hooks/mutex_held",
    // `process.argv` and the arguments' readers under it (#2196), demanded where it is read.
    "std/lang/hooks/process_argv",
    // The environment's variables (`#env-sys`, #2196), demanded where `processEnv` is live.
    "std/lang/hooks/process_env",
    // The string searches, which the prelude's methods call by role (`hookCall`, #2198).
    "std/lang/string/search",
    // The other string methods in Velt, called by role too (#2198).
    "std/lang/string/trim",
    "std/lang/string/fill",
    "std/lang/string/join",
    "std/lang/string/split",
    "std/lang/string/replace",
    "std/lang/string/case",
    // A code unit of a string that is not ASCII (#2816), demanded by `strCharCodeAt`
    // (`Construct::CharCode`).
    "std/lang/string/positions",
    // `Date`'s zone name and its table, which the prelude's `toTimeString` calls by role (#3152).
    "std/lang/hooks/date_zone_name",
    // A byte range as a string, which the prelude's `utf8Slice` calls by role (#2196).
    "std/lang/bytes/range_text",
    "std/lang/bytes/encoded_text",
    // The CPU's features (#3222 step 3): every program with an entry demands it (`velt_main`
    // calls `cpuStart` first thing; velt_sema `lazy_std` `cpu_hook`).
    "std/lang/hooks/cpu",
    // The check's work (std/lang/cpu/start.velt calls it by role), prebuilt where the build links
    // its object.
    "std/lang/hooks/cpu_found",
    // A string's copy and drop (#2196 track K S4): every program demands them (lowering calls
    // them for every heap string; velt_sema `lazy_std` `string_core`), prebuilt where the build
    // links their object.
    "std/lang/hooks/str_core",
];

/// The qualified names of the hooks named in `names` ([`ON_DEMAND_FLOAT`]).
pub fn on_demand(names: &'static [&'static str]) -> impl Iterator<Item = &'static str> {
    super::HOOKS
        .iter()
        .filter(move |h| names.contains(&h.name))
        .map(super::Hook::qualified)
}
