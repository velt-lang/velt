//! The std functions the compiler calls, in one table (docs/internals/design/std-layout.md §10b).
//! CONTRACT FILE — changes need maintainer review (docs/internals/contracts/README.md).
//!
//! Lowering turns some language features into calls of std code written in Velt: `n.toString(16)`
//! calls `f64ToString`, a template over an `any` calls `anyText`, `delete p[k]` of a proxy calls
//! `anyDeleteProxy`. These *hooks* live in `std/lang/hooks/`, as ordinary functions (and a few
//! classes) that no program can name: `lang/` is not importable (`std_modules::importable`), and
//! nothing re-exports them into the prelude or a global. A few live next to what they need (a
//! `Proxy`'s array methods, `this` functions, typed arrays' bytes; outside `lang/`, `Set`'s
//! adapter, not exported). The compiler names a hook only through this table:
//! `std_hook!(f64_to_string)` is its qualified name (`"std/lang/hooks/number::f64ToString"`), the
//! form sema resolves in the code it writes (`Ctx::std_def`: an identifier or type name spelled
//! that way, which no source can write) and lowering finds a definition by. The built-in methods
//! of values held as `any` (`anyStr_<method>`, std/lang/hooks/any_methods.velt) are rows too,
//! flagged `method(…)` with their receiver ([`any_methods`]): lowering finds a receiver's
//! methods by row (`velt_vir` `any_builtin.rs`), not by a name prefix.
//!
//! Each entry gives the hook's signature in a small type language (`sig(<A>(&string, i64) ->
//! void)`, `class`, or `decorator` for a compile-time decorator the compiler acts on, #2203;
//! [`crate::hook_sig`]), which the table turns into a [`Sig`]: `velt_sema`'s
//! test of this table checks every hook module of std whole and walks each entry's definition
//! against it (types, type parameters, `throws` and passing modes), so renaming or
//! changing a hook fails the build, not a program. `velt_vir` generates a typed call builder for
//! each lowered function hook from the same tokens ([`std_hook_table!`]).
//! `lowered` marks the hooks lowering, the optimizer or a backend call: nothing in the checked
//! code refers to them, so lazy std checks them with the prelude (`velt_sema` `lazy_std`), unless
//! the entry lists the constructs whose lowering calls it ([`crate::hook_demand`]).
//!
//! An entry's `bench(…)` names the program of `bench/stdport/` that measures the hook against the
//! Rust it replaced when the runtime's work moved into std (#2196); `velt_common`'s test
//! `hook_benches.rs` checks that each program exists and that every ported hook is warmed.
//!
//! ```
//! use velt_common::{std_hook, std_hook_name};
//! assert_eq!(std_hook!(f64_to_string), "std/lang/hooks/number::f64ToString");
//! assert_eq!(std_hook_name!(f64_to_string), "f64ToString");
//! ```

pub use crate::hook_demand::{Construct, ConstructSet, HookSet};
pub use crate::hook_sig::{FnSig, Mode, Param, Sig, T};

#[macro_use]
mod hook;
pub use hook::Hook;
#[macro_use]
mod transfer_hooks;
#[macro_use]
pub mod any_methods;
pub use any_methods::Receiver;
#[macro_use]
mod yield_hooks;
#[macro_use]
mod weak_hooks;
#[macro_use]
mod inspect_layout_hooks;
#[macro_use]
mod string_hooks;
#[macro_use]
mod module_hooks;
#[macro_use]
mod object_hooks;
#[macro_use]
mod decorator_hooks;
#[macro_use]
mod drop_hooks;
#[macro_use]
mod prelude_hooks;
#[macro_use]
pub mod iter_hooks;
#[macro_use]
mod promise_hooks;
#[macro_use]
mod tls_hooks;
#[macro_use]
mod any_hooks;
#[macro_use]
mod stdout_hooks;
#[macro_use]
mod inspect_hooks;
#[macro_use]
mod ffi_hooks;
#[macro_use]
mod fault_variant_hooks;
#[macro_use]
mod proxy_record_hooks;
#[macro_use]
mod outside_hooks;
pub use module_hooks::BLOCKS_MODULE_ENTRY;

/// The off-task hub's module (std/lang/hooks/share_off.velt): its hooks are live only once the
/// program holds a promise (velt_sema `lazy_std` `share_off_hooks`), wherever std is loaded.
pub const SHARE_OFF_MODULE_ENTRY: &str = "lang_hooks_share_off";

/// The modules of the methods of `Object.prototype` an object held as `any` answers
/// (std/lang/hooks/any_own.velt, any_own_proxy.velt): their hooks are live only in a program that
/// calls one (velt_sema `Ctx::calls_object_method`), wherever std is loaded.
pub const OWN_MODULE_ENTRIES: [&str; 2] = ["lang_hooks_any_own", "lang_hooks_any_own_proxy"];

// The table: these rows, then each `*_hooks.rs` file's (the `with_*_hooks!` chain), to `hooks!`.
with_outside_hooks! {
    // array.velt: array constructors.
    /// `new Array<T>(n).fill(v)` (`velt_sema` `array_ctor.rs`).
    array_filled => lang_hooks_array, "arrayFilled", sig(<A>(f64, &A) -> [A]);
    /// `new Array<T>(x).fill(v)` with an `x` that is no number.
    array_one => lang_hooks_array, "arrayOne", sig(<A, B>(&A, move B) -> B);
    /// `Array.from({ length: n }, f)`.
    array_from_length => lang_hooks_array, "arrayFromLength", sig(<A>(i64, &Fn((i64) -> A throws any)) -> [A] throws any);

    // pow.velt: `**` on floats.
    /// `a ** b` and `Math.pow` on floats (`velt_vir` `lower/ops.rs`): V8's results, through
    /// glibc's algorithm in Velt (std/lang/math/pow.velt, #1676).
    pow_f64 => lang_hooks_pow, "powF64", sig((f64, f64) -> f64), lowered, constructs(PowFloat),
        bench("pow");
    // pow_int.velt: `**` on integers.
    /// `a ** b` on integers (`velt_vir` `lower/ops.rs`), operands widened to `i64`: wrapping,
    /// a negative exponent gives 0 (1 for the base 1).
    pow_i64 => lang_hooks_pow_int, "powI64", sig((i64, i64) -> i64), lowered, constructs(PowInt),
        bench("pow_int");

    // number.velt: numbers as text, and the conversions of a float index.
    /// `n.toString(radix)` of a float (`velt_sema` `builtins.rs`).
    f64_to_string => lang_hooks_number, "f64ToString", sig((f64, f64) -> string);
    /// `n.toString(radix)` of a signed integer.
    i64_to_string => lang_hooks_number, "i64ToString", sig((i64, f64) -> string);
    /// `n.toString(radix)` of an unsigned integer.
    u64_to_string => lang_hooks_number, "u64ToString", sig((u64, f64) -> string);
    /// `Math.imul`-like `(a * b) | 0` of two int32 values (`velt_sema` `int32.rs`, numrep).
    mul_to_int32 => lang_hooks_number, "mulToInt32", sig((f64, f64) -> i32), lowered;
    /// An array index written as a float (`xs[i]` with `i: number`):
    /// https://veltlang.com/docs/reference/types/ "Numbers".
    float_index => lang_hooks_number, "floatIndex", sig((f64) -> usize), lowered;
    /// A float position argument (`xs.at(i)`, `s.slice(i)`).
    float_position => lang_hooks_number, "floatPosition", sig((f64) -> usize), lowered;
    /// `s[i]` of a string with `i: number` (`velt_sema` `str_index_uses.rs`).
    string_index => lang_hooks_number, "stringIndex", sig((&string, f64) -> string);
    // number_digits.velt: numbers rounded to a number of digits, which std calls by role.
    /// `x.toExponential(digits)` (`digits` below 0: omitted; the prelude's method).
    number_to_exponential => lang_hooks_number_digits, "toExponentialText", sig((f64, i64) -> string),
        prebuilt;
    /// `x.toPrecision(precision)` (the prelude's method).
    number_to_precision => lang_hooks_number_digits, "toPrecisionText", sig((f64, i64) -> string),
        prebuilt;
    /// `x.toFixed(digits)` from the exact digits: what std's `toFixed` (velt/lang/number/fixed)
    /// can't do in 64 bits, and `toFixed` through `any`.
    number_to_fixed => lang_hooks_number_digits, "toFixedText", sig((f64, i64) -> string),
        prebuilt;
    /// A decimal literal of `Number(s)` or `parseFloat(s)` (velt/lang/number/parse) that 64 bits
    /// don't settle, from its bytes `start` to `end`.
    number_parse_long => lang_hooks_number_parse, "longDecimalValue", sig((&string, usize, usize) -> f64),
        prebuilt;
    /// `Number(s)` of a string held as `any` (`any` to number, a numeric key of an `any`'s
    /// array): velt/lang/number/parse's `toNumber`, which the prelude's `Number` calls too.
    str_to_number => lang_hooks_string_number, "stringNumber", sig((&string) -> f64), lowered,
        constructs(DynamicNumber), bench("parse_float");
    /// The cycle guard of deep equality (std/lang/hooks/deep_eq.velt): lowering's `==` on an
    /// aggregate that can hold itself starts comparing a pair of objects with it (Vitest's rule,
    /// `node` false; `deepEqual`'s generated code passes true for Node's).
    deep_eq_enter => lang_hooks_deep_eq, "deepEqEnter", sig((u64, u64, bool) -> u8), lowered,
        constructs(DeepEq), bench("deep_equal");
    /// Ends the comparison `deep_eq_enter` last started.
    deep_eq_leave => lang_hooks_deep_eq, "deepEqLeave", sig((bool) -> void), lowered,
        constructs(DeepEq), bench("deep_equal");
    /// `String(x)` of any float by std's float printing (velt/lang/number/format), for code that
    /// doesn't load it: std's own (the JSON writers, `StringBuilder`, the digits of
    /// `toExponential()`) and the float hooks of velt/lang/hooks/number_text and number_write.
    number_shortest => lang_hooks_number_shortest, "shortestText", sig((f64) -> string),
        prebuilt;
    /// `s.localeCompare(t)` (only std calls it: the method, and `any_str_locale_compare`).
    locale_order => lang_string_collate, "localeOrder", sig((&string, &string) -> i64),
        bench("locale_compare");
    /// `String(v)` of a signed integer: `${v}` alone, `v.toString()` (`velt_vir` `template.rs`).
    /// `IndexCheck`: the message of an out-of-bounds signed index. Sema casts every index it
    /// builds to an unsigned type, so no program reaches that call; only `velt_vir`'s
    /// `hook_demand` test does, with an index made signed by hand. Lowering still handles one.
    int_text => lang_hooks_number_text, "intText", sig((i64) -> string), lowered,
        bench("int_to_string"),
        constructs(TextInt, IndexCheck);
    /// `String(v)` of an unsigned integer.
    uint_text => lang_hooks_number_text, "uintText", sig((u64) -> string), lowered,
        bench("int_to_string"),
        constructs(TextUint, IndexCheck, Dynamic);
    /// A signed integer appended to a builder: a template's `${v}` (`velt_vir` `strbuf.rs`).
    int_push => lang_hooks_number_text, "intPush", sig((&mut string, i64) -> void), lowered,
        bench("int_to_string"),
        constructs(TextInt, Format, Dynamic);
    /// An unsigned integer appended to a builder.
    uint_push => lang_hooks_number_text, "uintPush", sig((&mut string, u64) -> void), lowered,
        bench("int_to_string"),
        constructs(TextUint, Format, Dynamic);
    /// A signed integer and the byte after it (a space or the newline) written to a stream in one
    /// write: a `console.log` argument (`velt_vir` `console.rs`). `Format`, like `int_push`, which
    /// prints it when the line isn't all scalars: the same demand, not a narrower one
    /// (`hook_demand.rs`).
    int_write => lang_hooks_number_text, "intWrite", sig((u32, i64, u8) -> void), lowered,
        constructs(Format);
    /// An unsigned integer and the byte after it, as `int_write`.
    uint_write => lang_hooks_number_text, "uintWrite", sig((u32, u64, u8) -> void), lowered,
        constructs(Format);
    /// A float as `console.log` prints it and the byte after it: a whole number below 2^53 other
    /// than `-0` by `whole_number_write`, anything else by std's float printing
    /// (`number_shortest`). It holds no integer hook, so a printed float checks no integer
    /// printing. numrep turns a call with such an `x` into one of `int_write` where the program
    /// has that, else of `whole_number_write`.
    number_write => lang_hooks_number_write, "numberWrite", sig((u32, f64, u8) -> void), lowered,
        constructs(WriteFloat);
    /// A whole number below 2^53 other than `-0`, as an `i64`, and the byte after it, as
    /// `number_write` writes the float, by digits of its own (no integer hook): `number_write`'s
    /// and numrep's.
    whole_number_write => lang_hooks_number_write, "wholeNumberWrite", sig((u32, i64, u8) -> void),
        lowered, constructs(WriteFloat);
    /// `String(x)` of a float (`velt_vir` `template.rs`), whole numbers included, by std's float
    /// printing (`number_shortest`), so that it holds no integer printing. `velt_opt` numrep
    /// turns a call with a whole `x` into one of `int_text` where the program has that. `TextFloat` also covers a numeric
    /// key read through `any` or a proxy (`velt_vir` `any_has.rs`, `any_member.rs`, `any_proxy.rs`,
    /// `proxy_throws.rs`).
    number_text => lang_hooks_number_text, "numberText", sig((f64) -> string), lowered,
        bench("float_to_string"), constructs(TextFloat);
    /// A float appended to a builder, as `number_text`; numrep turns a call with a whole `x` into
    /// `int_push`.
    number_push => lang_hooks_number_text, "numberPush", sig((&mut string, f64) -> void), lowered,
        bench("float_to_string"), constructs(TextFloat);
    /// A float appended to a builder as `console.log` prints it (`-0` is `-0`), as `number_push`
    /// otherwise: the formatting glue (`velt_vir` `glue/format.rs`, `console.rs`).
    number_inspect_push => lang_hooks_number_text, "numberInspectPush",
        sig((&mut string, f64) -> void), lowered, constructs(TextFloat);
    /// `String(x)` of a float, all of it by std's printing (velt/lang/number/format): lowering
    /// calls it instead of `number_text` where its module is loaded ([`ON_DEMAND_MODULES`], for a
    /// program that converts an operand that may be a float).
    float_text => lang_hooks_number_float, "floatText", sig((f64) -> string), lowered, fallback,
        bench("float_to_string");
    /// A float appended to a builder, as `float_text`.
    float_push => lang_hooks_number_float, "floatPush", sig((&mut string, f64) -> void), lowered, fallback,
        bench("float_to_string");

    // prebuilt_probe.velt: tests of prebuilt hook modules, called only by veltc's tests (by role).
    /// The first `digits` digits of `x`'s whole part (`|x|` below 2^53), from an `u8[]`.
    prebuilt_probe_text => lang_hooks_prebuilt_probe, "probeText", sig((f64, i64) -> string),
        prebuilt;
    /// The decimal digits of `s` from byte `start` to `end`, as a number, negated (`negate`).
    prebuilt_probe_value => lang_hooks_prebuilt_probe, "probeValue",
        sig((&string, usize, usize, bool) -> f64), prebuilt;
    /// `STR_EPOCH` as the object reads it: the program's word (`prebuilt.rs` "State").
    prebuilt_probe_epoch => lang_hooks_prebuilt_probe, "probeEpoch", sig(() -> u64), prebuilt;
    /// `PROBE_MARK` as the object reads it: one value per thread with the program's.
    prebuilt_probe_mark => lang_hooks_prebuilt_probe, "probeMark", sig(() -> u64), prebuilt;

    // process_statics.velt: the process-wide statics std shares between a program and the
    // prebuilt objects it links (#2779).
    /// The epoch of std's cache of the last position translations (std/lang/string/positions.velt):
    /// bumped by std when a string buffer the cache may remember is freed or moved
    /// (std/lang/string/buffer_count.velt, buffer_alloc.velt).
    str_epoch => lang_hooks_process_statics, "STR_EPOCH", process_static, lowered;
    /// `performance.now()`'s time origin (clock.velt), which the executor's object on
    /// WebAssembly reads with the program (`prebuilt::EXECUTOR`): not in the runtime's table.
    clock_origin => lang_hooks_process_statics, "CLOCK_ORIGIN", process_static, lowered;
    /// The performance counter's frequency on Windows (clock_win32.velt), which the Mutex hooks'
    /// object reads with the program: not in the runtime's table.
    clock_frequency => lang_hooks_process_statics, "CLOCK_FREQUENCY", process_static, lowered;
    /// The environment's lock (std/process/env_posix.velt) and which of velt's variables the
    /// program set (env_hidden.velt), which the executor's object on WebAssembly reads with the
    /// program (its debug switches read variables): not in the runtime's table.
    env_lock => lang_hooks_process_statics, "ENV_LOCK", process_static, lowered;
    env_own => lang_hooks_process_statics, "ENV_OWN", process_static, lowered;
    /// The executor's link to the off-task hub (share_off_link.velt), which `velt_main` arms and
    /// the executor's object on WebAssembly reads: not in the runtime's table.
    share_off_link => lang_hooks_process_statics, "SHARE_OFF_LINK", process_static, lowered;
    /// std's checking allocator (heap_check_state.velt): its mode and state block, which the
    /// prebuilt objects of a build that links a debug runtime check and count blocks with too:
    /// not in the runtime's table.
    heap_check => lang_hooks_process_statics, "HEAP_CHECK", process_static, lowered;

    // process.velt: the builtin `process` namespace (`velt_sema` `process.rs`).
    /// `process.stdout.write(s)` / `process.stderr.write(s)`.
    process_write => lang_hooks_process, "processWrite", sig((u32, &string) -> bool);
    /// `process.env.NAME` / `process.env[name]`.
    process_env => lang_hooks_process, "processEnv", sig((&string) -> or_undefined(string));
    /// The variable `name` as the OS's environment module gives it (`#env-sys`), by role from
    /// `processEnv`, so that the module loads only where live code reads a variable.
    process_env_read => lang_hooks_process_env, "envRead", sig((&string) -> or_undefined(string));
    /// `process.argv`.
    process_argv => lang_hooks_process, "processArgv", sig(() -> [string]);
    /// `process.pid`.
    process_pid => lang_hooks_process, "processPid", sig(() -> f64);
    /// The mark of the top-level `await`s after it (`velt_sema` `top_level_await.rs`); lowering
    /// replaces its calls by the runtime's (`async_fn/suspend.rs`).
    top_level_await_at => lang_hooks_process, "topLevelAwaitAt", sig((&string) -> void), lowered;
    /// The mark of a write of standard output on this thread, before each `console.log` (velt_vir
    /// `console.rs`): velt/sync's hand-offs publish the thread's buffered output only when it is
    /// set (std/sync/output.velt, #2771).
    stdout_written => lang_hooks_process, "stdoutWritten", sig(() -> void), lowered;

    // clock.velt: `Date.now()` and `performance.now()` over the OS's clocks (`#clock`), called
    // in a program that reads one; the prelude's `Date` imports the module, so it is always loaded.
    /// `performance.now()`: milliseconds since the time origin.
    perf_now => lang_hooks_clock, "perfNow", sig(() -> f64), lowered,
        bench("clock_now"), constructs(Clock);
    /// `Date.now()` (and `new Date()`'s time): milliseconds since the Unix epoch.
    date_now => lang_hooks_clock, "dateNow", sig(() -> i64), lowered,
        bench("clock_now"), constructs(Clock);
    /// `performance.now()`'s time origin, stamped by `velt_main` first thing (velt_vir `entry.rs`).
    clock_start => lang_hooks_clock, "clockStart", sig(() -> void), lowered, constructs(Clock);

    // mutex.velt: a `Mutex`'s lock (#2196), inline on every target: a compare-and-swap of its lock
    // word, the waiting (`mutex_lock_slow`) only when the lock is taken or a thread waits (on
    // WebAssembly's one thread, a deadlock's panic). No runtime has one (#4079).
    /// `m.with(f)`'s lock of the word at the address.
    mutex_lock => lang_hooks_mutex, "mutexLock", sig((usize) -> void), lowered,
        bench("mutex_with"), constructs(Mutex);
    /// `m.with(f)`'s unlock of the word at the address.
    mutex_unlock => lang_hooks_mutex, "mutexUnlock", sig((usize) -> void), lowered,
        bench("mutex_with"), constructs(Mutex);

    // unwind.velt: the panic path in std (docs/internals/design/unwinding.md), in a program that
    // calls `catchUnwind`; its module is loaded on demand.
    /// Every panic of such a program: `(message)`. It raises Velt's exception when a
    /// `catchUnwind` is active on the thread, and calls `panicExit` otherwise.
    panic_raise => lang_hooks_unwind, "panicRaise", sig((&string) -> never), lowered, constructs(CatchUnwind);
    // panic.velt: the end of every other panic (#2196); process.velt imports the module, so
    // every program loads it.
    /// `(message, flush)`: stdout flushed unless the panic is the writer's own, `panic: <message>`
    /// to stderr, exit code 101 (`velt_vir` `lower/cfg.rs` `panic_exit`).
    panic_exit => lang_hooks_panic, "panicExit", sig((&string, bool) -> never), lowered;
    /// `(key)`: a member key known only at run time as a panic's message shows it, a symbol's
    /// without its U+FFFF (`velt_vir` `lower/any_member.rs` `panic_with_key`).
    panic_key_text => lang_hooks_panic, "panicKeyText", sig((&string) -> string), lowered;
    // uncaught.velt: where the last error was thrown on this thread and the report of an uncaught
    // error (#2196); process.velt imports the module, so every program loads it. The first two
    // name no extern they replace: std's slot (thrown_at.velt) was always its own natively.
    /// `(loc)`: at a `throw`, its location (a static string's address, or null) becomes the
    /// thread's (`velt_vir` `lower/errors.rs`).
    set_thrown_at => lang_hooks_uncaught, "setThrownAt", sig((or_null(Ptr(u8))) -> void), lowered;
    /// `(loc)`: after a call that threw (out of std), its location, where the thread has none.
    fill_thrown_at => lang_hooks_uncaught, "fillThrownAt", sig((or_null(Ptr(u8))) -> void), lowered;
    /// The thread's location (null: none), which an `Uncaught …` report appends.
    thrown_at => lang_hooks_uncaught, "thrownAt", sig(() -> or_null(Ptr(u8))), lowered;
    /// Before an `Uncaught …` report: returns on the first thread to report, and on it again;
    /// another thread waits there until the process ends.
    uncaught_report => lang_hooks_uncaught, "uncaughtReport", sig(() -> void), lowered;
    /// An `Uncaught …` report's text to stderr, after what stdout holds and past the writer's lock.
    uncaught_write => lang_hooks_uncaught, "uncaughtWrite", sig((&string) -> void), lowered;
    // heap.velt: a release build's allocator, mimalloc through `declare c` (#2196). velt_opt's
    // last step (`heap_calls`) turns the runtime allocator calls lowering emits into these.
    /// `velt_heap_alloc`'s job: `(size, align)`, the block's address.
    heap_alloc => lang_hooks_heap, "heapAlloc", sig((u64, u64) -> u64), lowered;
    /// `velt_heap_realloc`'s: `(p, old_size, align, new_size)`, the block's new address. Not called
    /// yet: array growth keeps the runtime's (velt_opt `heap_calls`).
    heap_realloc => lang_hooks_heap, "heapRealloc", sig((u64, u64, u64, u64) -> u64), lowered;
    /// `velt_heap_free`'s: `(p, size, align)`.
    heap_free => lang_hooks_heap, "heapFree", sig((u64, u64, u64) -> void), lowered;
    /// The buffer of `arrayZeroed` (`Buffer.alloc`, typed arrays): `(size, align)`, the address of
    /// `size` zero bytes from mimalloc's zeroed allocation. Lowering calls it itself.
    heap_alloc_zeroed => lang_hooks_heap, "heapAllocZeroed", sig((u64, u64) -> u64), lowered;
    /// `velt_main`'s first call in a build with std's checking allocator (`debug-runtime`,
    /// `velt_vir::LowerOptions::heap_checks`): it reads `VELT_DEBUG_ALLOC` and `VELT_RC_STATS`.
    heap_start => lang_hooks_heap, "heapStart", sig(() -> void), lowered;
    /// The end of `velt_main` in a build with std's checking allocator (`debug-runtime`,
    /// `velt_vir::LowerOptions::heap_checks`): `(code, statics table)`, after stdout's flush. With
    /// the counters on (`VELT_RC_STATS=1`) and a code of 0, what the static atomics hold goes
    /// first (the table's release); then the `rc stats:` report, and the quarantine's check.
    heap_end => lang_hooks_heap, "heapEnd", sig((i32, usize) -> void), lowered;
    /// In such a build, after a block that stays to the program's end is made (a static string
    /// box, velt_vir `str_box.rs`): the counters take it as freed.
    heap_kept => lang_hooks_heap, "heapKept", sig(() -> void), lowered;
    /// `endProcess`'s calls in such a build (velt_opt `heap_calls`): the report and the check of
    /// `heapEnd`, then the exit.
    heap_exit => lang_hooks_heap, "heapExit", sig((i32) -> never), lowered;
    // exit.velt: the process's start and end (#2196 M3); panic.velt imports it, so every program
    // loads it.
    /// `velt_main`'s first call on a native target (`velt_vir` `lower/entry.rs`): `SIGPIPE`
    /// ignored on macOS and Linux, before anything else runs.
    process_start => lang_hooks_exit, "processStart", sig(() -> void), lowered;
    /// `process.exit(code)` and lowering's other exits: `(code)`. Out of line, so that a build with
    /// std's checking allocator calls `heapExit` in its place (velt_opt `heap_calls`).
    process_exit => lang_hooks_exit, "endProcess", sig((i32) -> never), lowered;
    /// cpu.velt, after the statics (`entry.rs`, #3222): the `--cpu` check; cpu_found.velt its work.
    cpu_start => lang_hooks_cpu, "cpuStart", sig(() -> void), lowered;
    cpu_found => lang_hooks_cpu_found, "cpuFound", sig(() -> u64), prebuilt;
    cpu_word_of => lang_hooks_cpu_found, "cpuWordOf", sig((u64) -> u64), prebuilt;
    cpu_refuse => lang_hooks_cpu_found, "cpuRefuse", sig((u64, u64) -> never), prebuilt;
    // sched.velt: the executor in Velt (#2649), which runs every program's tasks.
    /// The program's thread, marked by `velt_main` first thing (#3085): the executor's worker 0
    /// starts only there (program_thread.velt).
    program_thread => lang_hooks_program_thread, "programThread", sig(() -> void), lowered, prebuilt;
    /// The C function of an `@export` begins its call, then ends it (#2196): the tasks a C
    /// library's thread starts meanwhile wait for its end, so its synchronous run comes first, as
    /// in JS (sched_foreign.velt).
    sched_export_enter => lang_hooks_sched, "schedExportEnter", sig(() -> void), lowered, prebuilt;
    sched_export_exit => lang_hooks_sched, "schedExportExit", sig(() -> void), lowered, prebuilt;
    /// Is this thread a C library's (neither a worker nor the program's)? velt/ffi's callback
    /// slots ask (std/ffi/callback_slots.velt, by `hookCall`), as they post with `sched_post`.
    sched_foreign => lang_hooks_sched, "schedForeign", sig(() -> bool), prebuilt;
    /// `(job, ctx)`: `job(ctx, cx)` run on worker 0 as a task of its own, from any thread
    /// (sched_foreign.velt `post`): a `NativeCallback`'s queued calls.
    sched_post => lang_hooks_sched, "schedPost", sig((usize, usize) -> void), prebuilt;
    /// `velt_main`'s root task run to its end: `(poll, state, stay)`.
    sched_block_on => lang_hooks_sched, "schedBlockOn", sig((usize, usize, u64) -> void), lowered, prebuilt;
    /// Natively, in a program that lends the first thread to a foreign loop (#2187 step 9,
    /// sched_foreign_loop.velt): `(failed, finish, state)`, the root of `main`'s `MainFailed` and
    /// `MainFinish` and its state, before `schedBlockOn` runs it.
    sched_foreign_root => lang_hooks_sched_foreign_loop, "schedForeignRoot", sig((usize, usize, usize) -> void), lowered;
    /// After an exported function's call, in such a program: what a foreign loop's handler made
    /// ready on the first thread wakes the loop.
    sched_foreign_called_back => lang_hooks_sched_foreign_loop, "calledBack", sig(() -> void), lowered;
    /// Before a call of a C function the program declares (or calls through a `CFunction`), in
    /// such a program: the module lock that a foreign loop's code holds goes, so the loop never
    /// waits in C with it (#4942).
    sched_foreign_before_c => lang_hooks_sched_foreign_loop, "beforeC", sig(() -> u8), lowered;
    /// After that call returned, with what `beforeC` answered: the loop's code holds the lock again.
    sched_foreign_after_c => lang_hooks_sched_foreign_loop, "afterC", sig((u8) -> void), lowered;
    /// `velt_main`'s root on a JS host (sched_host.velt): `(poll, state, size, finish, stay)`;
    /// the turns the host drives run it.
    sched_host_main => lang_hooks_sched_host, "schedHostMain", sig((usize, usize, u64, usize, u64) -> void), lowered, prebuilt;
    /// A host promise on a JS host: `(id)`, the leaf of the glue's promise `id`.
    sched_host_promise => lang_hooks_sched_host, "schedHostPromise", sig((u32) -> usize), lowered, prebuilt;
    /// A spawn from an initial state: `(poll, drop, state, size, align, result_size, result_drop,
    /// transfer)`, then whether the result is a `Result` (the root can reject); the handle.
    sched_spawn => lang_hooks_sched_spawn, "schedSpawn", sig((usize, usize, usize, u64, u64, u64, usize, usize, bool) -> usize), lowered, prebuilt;
    // The yields' rows: yield_hooks.rs.
    /// The end of `velt_main` with its exit code (0: the tasks left run).
    sched_finish => lang_hooks_sched, "schedFinish", sig((i32) -> void), lowered, prebuilt;
    /// A boxed promise of an initial state: `(poll, drop, state, size, align)`, lazy.
    sched_box => lang_hooks_sched, "schedBox", sig((usize, usize, usize, u64, u64) -> usize), lowered, prebuilt;
    /// Is a lazy promise one that the task that made it runs (`schedBox`'s mark)?
    sched_stays => lang_hooks_sched_node_transfer, "schedPromiseStays", sig((usize) -> bool), lowered, prebuilt;
    /// The promise of a call that a function returns is one that a new task may run, if it is lazy.
    sched_call_free => lang_hooks_sched_node_transfer, "schedCallFree", sig((usize) -> void), lowered, prebuilt;
    /// Is it one marked so?
    sched_free => lang_hooks_sched_node_transfer, "schedPromiseFree", sig((usize) -> bool), lowered, prebuilt;
    /// A promise started now (`(f, result_drop, rejecting)`), and one its owner gives up
    /// without cancelling it (`(f, quiet_drop)`).
    sched_start => lang_hooks_sched, "schedStart", sig((usize, usize, bool) -> void), lowered, prebuilt;
    sched_detach => lang_hooks_sched, "schedDetach", sig((usize, usize) -> void), lowered, prebuilt;
    /// The hand-over of a promise to another task: `(f, transfer_glue)` (#2854).
    sched_transfer => lang_hooks_sched_node_transfer, "schedTransfer", sig((usize, usize) -> void), lowered, prebuilt;
    /// Another holder of a promise: `(f, result_size, share_poll, result_drop)` (#2854).
    sched_share => lang_hooks_sched_share, "schedShare", sig((usize, u64, usize, usize) -> usize), lowered, prebuilt;
    /// `(f)`, the promise's identity (#1682, #2854).
    sched_fut_id => lang_hooks_sched_share, "schedFutId", sig((usize) -> u64), lowered, prebuilt;
    /// Converted promise `w` is an alias of `inner`: `(w, inner, quiet)`; the holders made from
    /// now on are views: `(on)` (#2854).
    sched_fut_alias => lang_hooks_sched_share_alias, "schedFutAlias", sig((usize, usize, usize) -> void), lowered, prebuilt;
    sched_fut_views => lang_hooks_sched_share_alias, "schedFutViews", sig((u8) -> void), lowered, prebuilt;
    /// Another holder of a promise in a program that runs nothing on the executor: `(f,
    /// result_size, share_poll, result_drop)`, a holder in the off-task hub (#2196 J).
    share_off => lang_hooks_share_off, "shareOff", sig((usize, u64, usize, usize) -> usize), lowered;
    /// The promise's identity there: `(f)` (#2196 J).
    share_off_id => lang_hooks_share_off, "shareOffId", sig((usize) -> u64), lowered;
    /// `velt_main`'s, in a program with a function C calls: the executor's link to the off-task
    /// hub, for a share on a C library's own thread (#2196 J).
    share_off_arm => lang_hooks_share_off, "shareOffArm", sig(() -> void), lowered;
    /// The wrapper of a converted promise takes the promise it wraps, `(fut, quiet_drop)`, and
    /// gives it back unpolled, `(fut, report_drop)`; whether a combinator handled the boxed promise
    /// whose state is at `(state)` (velt_vir `async_fn/widen.rs`, #4158).
    sched_wrapped => lang_hooks_sched_share_alias, "schedWrapped", sig((usize, usize) -> void), lowered, prebuilt;
    sched_converts => lang_hooks_sched_share_alias, "schedConverts", sig((usize, usize, usize, usize) -> void), lowered, prebuilt;
    sched_given_back => lang_hooks_sched_share_alias, "schedGivenBack", sig((usize, usize) -> void), lowered, prebuilt;
    sched_box_handled => lang_hooks_sched_share_alias, "schedBoxHandled", sig((usize) -> bool), lowered, prebuilt;
    /// The `n` promises at `futs` go to a combinator, which handles them: `(futs, n, quiet_drop)`.
    sched_handled => lang_hooks_sched, "schedHandled", sig((usize, u64, usize) -> void), lowered, prebuilt;
    /// `Promise.all` over an array: `(futs, n, result_size, results, result_drop, reject)`, the
    /// join's heap future (#2944).
    sched_all => lang_hooks_sched_all, "schedAll", sig((usize, u64, u64, usize, usize, bool) -> usize), lowered, prebuilt;
    /// The join `schedAll` just made goes to another task with its inputs: whether they could.
    sched_all_hand => lang_hooks_sched_all, "schedAllHand", sig((usize) -> bool), lowered, prebuilt;
    /// `Promise.race` and `Promise.any` over an array: `(futs, n, result_size, reject_drop,
    /// first_ok)`, the race's heap future (#2196).
    sched_race => lang_hooks_sched_race, "schedRace", sig((usize, u64, u64, usize, bool) -> usize), lowered, prebuilt;
    /// What `console.log` of a promise peeks at: `(f)`, 1 when it settled with its result
    /// in its slot.
    sched_peek => lang_hooks_sched, "schedPeek", sig((usize) -> u32), lowered, prebuilt;
    /// The microtask step of an `await`: `(cx)`, the ticket; then whether its turn has come:
    /// `(ticket, cx)`.
    sched_await_tick => lang_hooks_sched, "schedAwaitTick", sig((usize) -> u64), lowered, prebuilt;
    /// The first step of an `await Promise.all([…])` compiled in place, or the place in the queue it keeps
    /// when an input settles before the others: `(cx, place, settled)`.
    sched_all_tick => lang_hooks_sched, "schedAllTick", sig((usize, u64, bool) -> u64), lowered, prebuilt;
    /// Input `j` of such an `all` rejected before input `i`, which rejects in this poll, though its
    /// reaction hasn't run yet: `(i, j, wraps)`.
    sched_all_behind => lang_hooks_sched, "schedAllBehind", sig((usize, usize, bool) -> u32), lowered, prebuilt;
    sched_await_ready => lang_hooks_sched, "schedAwaitReady", sig((u64, usize) -> u32), lowered, prebuilt;
    /// `velt_sched_microtask`'s (std/prelude/promise.velt's extern): the heap future.
    sched_microtask => lang_hooks_sched, "schedMicrotask", sig(() -> usize), lowered, prebuilt;
    /// `velt_sched_latch_new`'s, `_free`'s, `_open`'s and `_wait`'s (std/lang/promise/settle.velt's
    /// externs): a latch is its address; a wait is a heap future.
    sched_latch_new => lang_hooks_sched, "schedLatchNew", sig(() -> u64), lowered, prebuilt;
    sched_latch_free => lang_hooks_sched, "schedLatchFree", sig((u64) -> void), lowered, prebuilt;
    sched_latch_open => lang_hooks_sched, "schedLatchOpen", sig((u64) -> void), lowered, prebuilt;
    sched_latch_wait => lang_hooks_sched, "schedLatchWait", sig((u64) -> usize), lowered, prebuilt;
    /// The process lifetime's: `velt_sched_keep_alive_acquire`'s and `_release`'s (a ref'd timer),
    /// `velt_sched_timer_unref_due`'s (a heap future), and where the top-level `await` waits (on
    /// every target; velt_vir `async_fn/suspend.rs`).
    sched_keep_alive_acquire => lang_hooks_sched, "schedKeepAliveAcquire", sig(() -> void), lowered, prebuilt;
    sched_keep_alive_release => lang_hooks_sched, "schedKeepAliveRelease", sig(() -> void), lowered, prebuilt;
    sched_unref_due => lang_hooks_sched, "schedUnrefDue", sig(() -> usize), lowered, prebuilt;
    sched_tla_at => lang_hooks_sched, "schedTlaAt", sig((&string) -> void), lowered, prebuilt;
    /// A spawn of a heap future: `(f, result_size, result_drop)`, then whether the result is a
    /// `Result` (the root can reject), the handle; then the pin of the next spawn (`(worker)`:
    /// the next spawn is pinned to that worker).
    sched_spawn_fut => lang_hooks_sched_spawn, "schedSpawnFut", sig((usize, u64, usize, bool) -> usize), lowered, prebuilt;
    sched_pinned => lang_hooks_sched, "schedPinned", sig((i64) -> void), lowered, prebuilt;
    /// `sleep`: `(ms)`, a heap future; then the Node timer order's `velt_sched_timer_new`,
    /// `_turn`, `_again`, `_clear`, `_free`, then `velt_sched_uncaught_now`.
    sched_sleep => lang_hooks_sched, "schedSleep", sig((i64) -> usize), lowered, prebuilt;
    sched_timer_new => lang_hooks_sched, "schedTimerNew", sig((i64) -> u64), lowered, prebuilt;
    sched_timer_turn => lang_hooks_sched, "schedTimerTurn", sig((u64, u64) -> usize), lowered, prebuilt;
    sched_timer_again => lang_hooks_sched, "schedTimerAgain", sig((u64, i64) -> void), lowered, prebuilt;
    sched_timer_clear => lang_hooks_sched, "schedTimerClear", sig((u64) -> void), lowered, prebuilt;
    sched_timer_free => lang_hooks_sched, "schedTimerFree", sig((u64) -> void), lowered, prebuilt;
    sched_uncaught_now => lang_hooks_sched, "schedUncaughtNow", sig(() -> void), lowered, prebuilt;
    /// `velt_sched_task_id`'s (std/lang/promise/settle.velt's extern): the id of the task being
    /// polled, 0 outside a task.
    sched_task_id => lang_hooks_sched, "schedTaskId", sig(() -> u64), lowered, prebuilt;
    // sched_cells.velt: the debug cell check under the executor in Velt (debug builds).
    /// A new cell (`(cell, name)`), a use, a hand-over to another task (`(cell)`), a fresh copy
    /// for another task (`(cell, from)`) and a free (velt_vir `lower/cells.rs`).
    sched_cell_new => lang_hooks_sched_cells, "schedCellNew", sig((usize, &string) -> void), lowered, prebuilt;
    sched_cell_use => lang_hooks_sched_cells, "schedCellUse", sig((usize) -> void), lowered, prebuilt;
    sched_cell_give => lang_hooks_sched_cells, "schedCellGive", sig((usize) -> void), lowered, prebuilt;
    sched_cell_copy => lang_hooks_sched_cells, "schedCellCopy", sig((usize, usize) -> void), lowered, prebuilt;
    sched_cell_free => lang_hooks_sched_cells, "schedCellFree", sig((usize) -> void), lowered, prebuilt;
    // The executor in Velt's blocking pool (std/lang/hooks/sched_blocking.velt) and reactor
    // (sched_io.velt), which the `std-scheduler` variants of `#fs-rt`, `#process-rt`, `#net-dns`
    // and velt/net's address lookup call by role (`hookCall`): a program loads them, and the
    // executor with them, only when live code runs a blocking job (#2882, velt_sema
    // `lazy_std/hook_stubs.rs`).
    /// Can this OS run the pool?
    sched_blocking_supported => lang_hooks_sched_blocking, "supported", sig(() -> bool);
    /// Runs a job on the pool and resolves with its result.
    sched_blocking_run => lang_hooks_sched_blocking, "run", sig(async <A>(move Fn(() -> A)) -> A);
    /// Runs a job that never waits on the calling thread and resolves with its result as `run`
    /// does (at the task's next poll): procfs and cgroup reads (std/fs/whole/pseudo_linux.velt).
    sched_blocking_ready => lang_hooks_sched_blocking, "ready", sig(async <A>(move Fn(() -> A)) -> A);
    /// Has this program's worker a reactor (an OS the executor's I/O supports)?
    sched_io_supported => lang_hooks_sched_io, "supported", sig(() -> bool);
    /// The `std-scheduler` variant of `#net-dns`'s resolver (std/net/dns/lookup_sched.velt).
    sched_dns_lookup => net_dns_lookup_sched, "dnsLookup", sig(async (move string) -> IoResult([string]));
    // The child processes on the executor's reactor (std/process/child/child_reactor.velt), which
    // the `std-scheduler` variant of `#child-rt` calls by role, each the twin of the default
    // variant's function of its name (std/process/child/rt.velt).
    sched_child_spawn => process_child_reactor, "childSpawn", sig((&CommandSpec) -> IoResult(u64));
    sched_child_pid => process_child_reactor, "childPid", sig((u64) -> u32);
    sched_child_exit_code => process_child_reactor, "childExitCode", sig((u64) -> i64);
    sched_child_wait => process_child_reactor, "childWait", sig(async (u64) -> IoResult(i32));
    sched_child_kill => process_child_reactor, "childKill", sig((u64, i32) -> IoStatus);
    sched_child_close => process_child_reactor, "childClose", sig((u64) -> void);
    sched_child_read => process_child_reactor, "childRead", sig(async (u64, u32, u64) -> IoResult([u8]));
    sched_child_read_string => process_child_reactor, "childReadString", sig(async (u64, u32, u64) -> IoResult(string));
    sched_child_write => process_child_reactor, "childWrite", sig(async (u64, move string) -> IoStatus);
    sched_child_close_stdin => process_child_reactor, "childCloseStdin", sig(async (u64) -> IoStatus);
    sched_child_output => process_child_reactor, "childOutput", sig(async (move CommandSpec, move string) -> IoResult(RawOutput));
    /// The exit after an uncaught error's report (`endProcess(code)` there): `(code)`.
    sched_exit => lang_hooks_sched, "schedExit", sig((i32) -> never), lowered, prebuilt;
    /// Before a spawned task's root reports its uncaught error (`velt_vir` `async_fn/value.rs`):
    /// rejections that wait for a turn's end, which came first, are decided and reported first
    /// (std/lang/hooks/sched_node_handed.velt, #4271).
    sched_uncaught_first => lang_hooks_sched_node_report, "schedUncaughtFirst", sig(() -> void), lowered, prebuilt;
    /// Whether an unclaimed rejection being dropped now goes quietly (`_Gunclaimed_` asks before
    /// it reports): its promise was handled, as by an awaiter dropped while it waited (#4247).
    sched_quiet => lang_hooks_sched_node_report, "schedQuiet", sig(() -> bool), lowered, prebuilt;
    /// Module state's `velt_module_state` (`(desc, slot)`), `_block` and `_ready` (workers).
    sched_module_state => lang_hooks_sched, "schedModuleState", sig((usize, u64) -> usize), lowered, prebuilt;
    sched_module_block => lang_hooks_sched, "schedModuleBlock", sig((usize) -> usize), lowered, prebuilt;
    sched_module_ready => lang_hooks_sched, "schedModuleReady", sig((usize, u64) -> void), lowered, prebuilt;

    // syntax.velt: what the parser writes some syntax as (velt_syntax `ast_names.rs`).
    /// `value satisfies T`.
    satisfies => lang_hooks_syntax, "satisfies", sig(<A>(move A) -> A);
    /// A getter in an object literal.
    object_get => lang_hooks_syntax, "objectGet", sig(<A>(&Fn(() -> A)) -> A);
    /// A setter in an object literal.
    object_set => lang_hooks_syntax, "objectSet", sig(<A>(move Fn((A) -> void)) -> Fn((A) -> void));
    /// `{ [key]: value }` with a key known only at run time.
    computed_key => lang_hooks_syntax, "computedKey", sig(<A>(move string, move A) -> Record(string, A));

    // adapt.velt: interface adapters of `unknown[]` and `Map<unknown, unknown>` (`velt_sema`
    // `iface_adapt.rs`).
    /// The `unknown[]` copy of an array an adapter passes for an `unknown[]` parameter.
    unknown_array_in => lang_hooks_adapt, "unknownArrayIn", sig((&unknown) -> [unknown]);
    /// The elements of that copy written back into the array after the call.
    unknown_array_out => lang_hooks_adapt, "unknownArrayOut", sig((&unknown, &[unknown]) -> void);
    /// The `Map<unknown, unknown>` copy of a map an adapter passes for such a parameter.
    unknown_map_in => lang_hooks_adapt, "unknownMapIn", sig((&unknown) -> Map(unknown, unknown));
    /// The entries of that copy written back into the map after the call.
    unknown_map_out => lang_hooks_adapt, "unknownMapOut", sig((&unknown, move Map(unknown, unknown)) -> void);

    // tuple_elements.velt: a tuple's array methods that call back (`velt_sema` `tuple_text.rs`).
    /// The elements of one tuple, read when a method reaches them.
    tuple_elements_class => lang_hooks_tuple_elements, "TupleElements", class;
    /// `TupleElements` of a tuple: an array of its elements for their type, and how to read one.
    tuple_elements => lang_hooks_tuple_elements, "tupleElements", sig(<A>(&[A], move Fn((i64) -> A)) -> TupleElements(A));

    // array_view.velt: an `any` holding an array viewed as `T[]` (`velt_vir` `array_view.rs`).
    /// One view's state: the original array and the mirror of its elements as `T`.
    array_view => lang_hooks_array_view, "ArrayView", class, lowered;
    /// A view of the array an `any` holds, as a `T[]`.
    array_view_new => lang_hooks_array_view, "arrayViewNew", sig(<A>(move any) -> ArrayView(A)), lowered;
    /// The mirror brought up to date with the original before a read of the whole view.
    array_view_sync => lang_hooks_array_view, "arrayViewSync", sig(<A>(&mut ArrayView(A)) -> void), lowered;
    /// The mirror written back to the original after a change through the view.
    array_view_flush => lang_hooks_array_view, "arrayViewFlush", sig(<A>(&ArrayView(A)) -> void), lowered;
    /// The mirror kept as it is before a write into it by address (a C buffer, `readSync`).
    array_view_keep => lang_hooks_array_view_bytes, "arrayViewKeep", sig(<A>(&mut ArrayView(A)) -> void), lowered;
    /// After that write: the elements it changed written back to the original.
    array_view_flush_kept => lang_hooks_array_view_bytes, "arrayViewFlushKept", sig(<A>(&mut ArrayView(A)) -> void), lowered;
    /// `array_view_flush` of the mirror's elements from an index on (after a `push`).
    array_view_flush_from => lang_hooks_array_view, "arrayViewFlushFrom", sig(<A>(&ArrayView(A), usize) -> void), lowered;
    /// `truncate` of a view: the original cut, nothing converted.
    array_view_truncate => lang_hooks_array_view, "arrayViewTruncate", sig(<A>(&mut ArrayView(A), usize) -> void), lowered;
    /// `push` onto a view: onto its mirror and its original, nothing converted.
    array_view_push => lang_hooks_array_view, "arrayViewPush", sig(<A>(&mut ArrayView(A), move A) -> void), lowered;
    /// `length` of a view: the original's, nothing converted.
    array_view_len => lang_hooks_array_view, "arrayViewLen", sig(<A>(&ArrayView(A)) -> usize), lowered;
    /// Before a read of element `i` of a view: the mirror up to date up to `i`.
    array_view_sync_at => lang_hooks_array_view, "arrayViewSyncAt", sig(<A>(&mut ArrayView(A), usize) -> void), lowered;
    /// Before a store over element `i` of a view: the mirror has a place for it, nothing read.
    array_view_sync_set => lang_hooks_array_view, "arrayViewSyncSet", sig(<A>(&mut ArrayView(A), usize) -> void), lowered;
    /// `array_view_sync_set` before the store of a value, which stands in the mirror for the
    /// elements no read asked for: none is converted.
    array_view_sync_store => lang_hooks_array_view, "arrayViewSyncStore", sig(<A>(&mut ArrayView(A), usize, &A) -> void), lowered;
    /// At a conversion to a view type whose `TypeError` a `catch` takes: the elements not in the
    /// mirror yet converted; `undefined`, or the first failure's message.
    array_view_check => lang_hooks_array_view, "arrayViewCheck", sig(<A>(&mut ArrayView(A)) -> any), lowered;
    /// `array_view_sync_at`, `array_view_sync_set` and `array_view_sync_len` there: whether every
    /// element converted is of the view's type.
    array_view_check_at => lang_hooks_array_view, "arrayViewCheckAt", sig(<A>(&mut ArrayView(A), usize) -> bool), lowered;
    array_view_check_set => lang_hooks_array_view, "arrayViewCheckSet", sig(<A>(&mut ArrayView(A), usize) -> bool), lowered;
    array_view_check_len => lang_hooks_array_view, "arrayViewCheckLen", sig(<A>(&mut ArrayView(A), bool) -> bool), lowered;
    /// The message of the element that wasn't.
    array_view_fault => lang_hooks_array_view, "arrayViewFault", sig(<A>(&mut ArrayView(A)) -> any), lowered;
    /// The view stops at a number its integer type can't hold from here on (`velt_vir` `any_kept.rs`).
    array_view_kept => lang_hooks_array_view, "arrayViewKept", sig(<A>(&mut ArrayView(A)) -> void), lowered;
    /// Before a change of a view's length (`push`, `pop`): the mirror of the original's length.
    array_view_sync_len => lang_hooks_array_view, "arrayViewSyncLen", sig(<A>(&mut ArrayView(A), bool) -> void), lowered;
    /// After a write of element `i` of a view: that element written back to the original (`stored`: it
    /// was replaced, not written into).
    array_view_flush_at => lang_hooks_array_view, "arrayViewFlushAt", sig(<A>(&ArrayView(A), usize, bool) -> void), lowered;
    /// `sort(cmp)` of a view: the mirror sorted by the stable sort and written back.
    array_view_sort => lang_hooks_array_view_sort, "arrayViewSort", sig(<A, B>(&mut ArrayView(A), &mut Fn((A, A) -> B), &mut Fn((B) -> bool)) -> void), lowered;

    // tuple_view.velt: a tuple viewed as a tuple of other element types (`velt_vir` `tuple_view.rs`).
    /// One tuple view's state: the original.
    tuple_view => lang_hooks_tuple_view, "TupleView", class, lowered, constructs(TupleView);
    /// A view of the array or tuple an `any` holds.
    tuple_view_new => lang_hooks_tuple_view, "tupleViewNew", sig((move any) -> TupleView), lowered, constructs(TupleView);
    /// Element `i` of a view's original.
    tuple_view_at => lang_hooks_tuple_view, "tupleViewAt", sig((&TupleView, usize) -> any), lowered, constructs(TupleView);
    /// Whether the mirror's element stays for the original's (the same value).
    tuple_view_keeps => lang_hooks_tuple_view, "tupleViewKeeps", sig(<A>(move A, &any) -> bool), lowered, constructs(TupleView);
    /// After a write of element `i` of a view: that element written to the original.
    tuple_view_set => lang_hooks_tuple_view, "tupleViewSet", sig((&TupleView, usize, move any) -> void), lowered, constructs(TupleView);
    /// Is any tuple view alive? Before a loop's copy without view tests, and after its calls.
    tuple_views_live => lang_hooks_tuple_view, "tupleViewsLive", sig(() -> bool), lowered, constructs(TupleView);

    // record.velt: `k in r` for a key known only at run time, and `===` on prototypes.
    /// `a === b` on prototypes (`velt_sema` `object_prototypes.rs`).
    prototype_same => lang_hooks_record, "prototypeSame", sig((&or_null(ObjectPrototype), &or_null(ObjectPrototype)) -> bool);
    /// `Object.getPrototypeOf(p)` of a prototype held as `any` (`object_prototypes.rs`).
    any_prototype_base => lang_hooks_record, "anyPrototypeBase", sig((&any) -> or_null(ObjectPrototype));
    /// `key in p` of a prototype for a key known only at run time (`velt_sema` `in_keys.rs`).
    prototype_in => lang_hooks_record, "prototypeIn", sig((&string, &ObjectPrototype) -> bool);
    /// `k in r` of a record for a key known only at run time (`velt_sema` `in_keys.rs`).
    record_in => lang_hooks_record, "recordIn", sig(<A>(&string, &Record(string, A)) -> bool);
    /// `record_in` in a program that calls `Object.create(null)`.
    record_in_maybe_null_proto => lang_hooks_record, "recordInMaybeNullProto", sig(<A>(&string, &Record(string, A)) -> bool);
    // error.velt: the report of an uncaught error (`velt_vir` `entry.rs`); where a class declares `get message()`, `Error`'s default message and `e.message` (`error_message.rs`).
    /// The first line of Node's report of an uncaught error (`E [TypeError]: m`).
    uncaught_header => lang_hooks_error, "uncaughtHeader", sig((&Error, &string) -> string), lowered;
    error_no_message => lang_hooks_error, "noMessage", sig(() -> string);
    error_message => lang_hooks_error, "errorMessage", sig((&Error) -> string), lowered, constructs(ErrorMessage);

    // thrown.velt: thrown values that are no `Error` (`velt_sema` `body/expr/thrown_values.rs`).
    /// The error `throw value` throws: `value` itself, or the `ThrownValue` that carries it.
    thrown_error => lang_hooks_thrown, "thrownError", sig((move any) -> Error);
    /// The thrown value an `Error` stands for, where it becomes an `any`.
    thrown_inside => lang_hooks_thrown, "thrownInside", sig((move Error) -> any);
    /// `e.message` where `e` may stand for one.
    thrown_message => lang_hooks_thrown, "thrownMessage", sig((&Error) -> string);
    /// The reason of a rejection as the type of a handler's parameter.
    reason_as => lang_hooks_thrown, "reasonAs", sig(<A>(&any) -> A throws any);
    /// `e as MyError` of an error that is none (`velt_sema` `downcast.rs`): a `TypeError` whose `cause` is `e`.
    error_not_as => lang_hooks_thrown, "errorNotAs", sig((move string, move Error) -> never throws any);

    // string.velt: the characters a `for...of` over a string iterates.
    /// The code points `for (const c of s)` iterates (`velt_sema` `loops.rs`).
    string_code_points => lang_hooks_string, "stringCodePoints", sig((&string) -> [string]);

    // iter.velt, async_iter.velt: iterable object literals.
    /// `{ async *[Symbol.asyncIterator]() { … } }` (`velt_sema` `object_method.rs`).
    async_iterable_object => lang_hooks_async_iter, "AsyncIterableObject", class;
    /// `{ *[Symbol.iterator]() { … } }` (`velt_sema` `object_method.rs`).
    iterable_object => lang_hooks_iter, "IterableObject", class;

    // json.velt: `JSON.parse(text) as T`, loaded with the global `JSON`
    // (std/prelude/global/json.velt).
    /// `JSON.parse(text)` with its type from the context (`velt_sema` `static_call.rs`).
    json_parse_from_context => lang_hooks_json, "jsonParseFromContext", sig(<A>(&string, &or_null(object("{ unknownKeys?: \"ignore\" | \"reject\", maxDepth?: i64, comments?: \"error\" | \"skip\", trailingCommas?: boolean }"))) -> A throws JsonError);
    // json_replace.velt: demanded, with std up front too (velt_loader `JSON_REPLACE_MODULES`).
    /// `JSON.stringify(value, replacer)` with a replacer function, called by role from the
    /// prelude's `jsonStringifyReplaced` (std/prelude/json/layout.velt).
    json_stringify_replaced => lang_hooks_json_replace, "jsonStringifyReplaced", sig(<A>(&A, &Fn((string, JsonValue) -> or_undefined(JsonValue))) -> string throws union(RangeError, TypeError));
    // json_revive.velt: demanded, as json_replace.velt is.
    /// `JSON.parse(text, reviver)` (`velt_sema` `json_callbacks.rs`).
    json_parse_revived => lang_hooks_json_revive, "jsonParseRevived", sig((&string, &Fn((string, any) -> any throws any)) -> any throws any);
    /// The same with a reviver of type `Function`, called with the member's holder as `this`.
    json_parse_revived_this => lang_hooks_json_revive, "jsonParseRevivedThis", sig((&string, &Function) -> any throws union(JsonError, RangeError));

    // proxy.velt: the operations on `any` that ask a proxy, used once a program has loaded `Proxy`
    // (std/prelude/global/proxy.velt).
    /// `deepEqual` / `toEqual` of a pair where one side is a proxy, through its traps (#4274;
    /// std/lang/hooks/proxy_equal.velt), from std/lang/equal/generated.velt's `equalDynamic`.
    /// `JSON.stringify` of a proxy held as `any`, from std/encoding/json/any.velt's `writeJsonAny`.
    json_write_proxy => lang_hooks_proxy_json, "jsonWriteProxy", sig((&mut StringBuilder, move any) -> bool);
    deep_eq_proxy => lang_hooks_proxy_equal, "deepEqProxy", sig((&any, &any, bool) -> bool);
    /// `delete o.k` / `delete o[k]` of an `any`: a proxy's `deleteProperty` trap (`proxy.rs`).
    any_delete_proxy => lang_hooks_proxy_delete, "anyDeleteProxy", sig((&any, &any) -> bool);
    /// `delete o.k` / `delete o[k]` of an `any` that may be a proxy, strict code: `""`, or the
    /// message of Node's `TypeError` the site throws (`proxy.rs`).
    any_delete_checked_proxy => lang_hooks_proxy_delete, "anyDeleteCheckedProxy", sig((&any, &any) -> string);
    /// `delete o[KEY]` of an `any` with a symbol constant `KEY` (`velt_sema` `proxy.rs`).
    any_delete_sym => lang_hooks_proxy, "anyDeleteSym", sig((&any, move string, symbol) -> bool);
    /// `Object.entries(o)` of an `any` that may be a proxy.
    any_entries_proxy => lang_hooks_proxy, "anyEntriesProxy", sig((move any) -> [tuple(string, any)]);
    /// Whether `for (const k in o)` of an `any` visits `k` at its turn (`for_in_proxy.rs`).
    any_for_in_has => lang_hooks_proxy, "anyForInHas", sig((&any, move string) -> bool);
    /// The keys `for (const k in o)` of an `any` visits (`velt_sema` `for_in_proxy.rs`).
    any_for_in_keys => lang_hooks_proxy, "anyForInKeys", sig((&any) -> [string]);
    /// `o[k]` of an `any` with a key that may be a symbol (`dynamic_member.rs`, `dynamic_write.rs`).
    any_get_key => lang_hooks_proxy, "anyGetKey", sig((move any, &any) -> any);
    /// `o[KEY]` of an `any` with a symbol constant `KEY` (`dynamic_member.rs`, `dynamic_write.rs`).
    any_get_sym => lang_hooks_proxy, "anyGetSym", sig((move any, &string, symbol) -> any);
    /// `k in o` of an `any` with a key that may be a symbol (`velt_sema` `proxy.rs`).
    any_has_key => lang_hooks_proxy, "anyHasKey", sig((&any, &any) -> bool);
    /// `Object.hasOwn(o, k)` of an `any` that may be a proxy.
    any_has_own_proxy => lang_hooks_proxy, "anyHasOwnProxy", sig((move any, move union(string, symbol)) -> bool);
    /// `Object.hasOwn(o, KEY)` of an `any` with a symbol constant `KEY` (`object_own.rs`).
    any_has_own_sym => lang_hooks_proxy, "anyHasOwnSym", sig((&any, &string, symbol) -> bool);
    /// `KEY in o` of an `any` with a symbol constant `KEY` (`velt_sema` `proxy.rs`).
    any_has_sym => lang_hooks_proxy, "anyHasSym", sig((&any, &string, symbol) -> bool);
    /// What a `for...of` over an `any`, or a spread of one, walks in place of a proxy
    /// (`velt_sema` `for_any.rs`).
    proxy_iterable => lang_hooks_proxy_walk, "proxyIterable", sig((move any) -> any throws TypeError);
    /// The same where an error has nowhere to go: it ends the process as uncaught.
    proxy_iterable_uncaught => lang_hooks_proxy_walk, "proxyIterableUncaught", sig((move any) -> any);
    /// The target of a proxy, or the value itself (`Object.getPrototypeOf`, `object_prototypes.rs`):
    /// also in a program that makes no proxy, whose casts make views.
    proxy_target_of => lang_hooks_proxy_walk, "proxyTargetOf", sig((move any) -> any);
    /// `Object.prototype.toString.call(v)` of an `any` where proxies exist: the tag a proxy's own
    /// `[Symbol.toStringTag]` gives, `""` for none (`velt_sema` `object_own.rs`).
    proxy_tag => lang_hooks_proxy_walk, "proxyTag", sig((move any) -> string);
    /// The same where an error has nowhere to go: it ends the process as uncaught.
    proxy_tag_uncaught => lang_hooks_proxy_walk, "proxyTagUncaught", sig((move any) -> string);
    /// `tag`, a class's own, but for a proxy whose `get` trap gave none.
    proxy_own_tag => lang_hooks_proxy_walk, "proxyOwnTag", sig((move any, move string) -> string);
    /// `tag`, a `Date`'s, an `Error`'s or a `RegExp`'s, but for a proxy.
    proxy_kind_tag => lang_hooks_proxy_walk, "proxyKindTag", sig((&any, move string) -> string);
    /// `Array.isArray(o)` of an `any` where proxies exist (`object_builtins.rs`, `dynamic*.rs`).
    any_is_array_proxy => lang_hooks_proxy, "anyIsArrayProxy", sig((&any) -> bool);
    /// `o[k] = v` of an `any` with a key that may be a symbol (`velt_sema` `dynamic_write.rs`).
    any_set_key => lang_hooks_proxy, "anySetKey", sig((move any, &any, move any) -> void);
    /// `o[KEY] = v` of an `any` with a symbol constant `KEY` (`velt_sema` `dynamic_write.rs`).
    any_set_sym => lang_hooks_proxy, "anySetSym", sig((move any, &string, symbol, move any) -> void);
    /// `Object.values(o)` of an `any` that may be a proxy.
    any_values_proxy => lang_hooks_proxy, "anyValuesProxy", sig((move any) -> [any]);
    /// `o.key` of a class getter on an instance brand holding a typed proxy (`proxy_getters.rs`).
    brand_getter_read => lang_hooks_proxy, "brandGetterRead", sig((move any, move string) -> any);
    /// `has_own_property` where proxies exist (`velt_sema` `proxy.rs`, `velt_vir` `any_proxy.rs`).
    has_own_property_proxy => lang_hooks_proxy, "HasOwnPropertyProxy", class, lowered;
    /// A typed proxy as the `any` it is (`velt_sema` `for_in_proxy.rs`).
    proxy_any => lang_hooks_proxy, "proxyAny", sig((move any) -> any);
    /// `"k" in x` of a typed proxy: its `has` trap (`velt_sema` `proxy.rs`).
    proxy_has => lang_hooks_proxy, "proxyHas", sig((&any, move string) -> bool);
    /// `Object.hasOwn(x, k)` of a typed proxy: its `getOwnPropertyDescriptor` trap.
    proxy_has_own_of => lang_hooks_proxy, "proxyHasOwnOf", sig((move any, move string) -> bool);
    /// `Object.keys(x)` of a typed proxy: the keys its traps list (`velt_sema` `proxy.rs`).
    proxy_keys_of => lang_hooks_proxy, "proxyKeysOf", sig((&any) -> [string]);
    /// `new Proxy(target, handler)` with a handler typed `any` (`velt_sema` `proxy.rs`).
    proxy_new_any => lang_hooks_proxy, "proxyNewAny", sig((move any, move any) -> any);
    /// `f.call(o)` of a class's method read through `any`: a proxy `o`'s `get` would run twice.
    proxy_call_check => lang_hooks_proxy, "proxyCallCheck", sig((&any) -> void);
    /// `{ ...o }` of an `any` that may be a proxy: its enumerable own entries, a record's with its symbol keys.
    spread_any_proxy => lang_hooks_proxy, "spreadAnyProxy", sig((&mut Record(string, any), &any) -> void);
    /// The member a symbol constant names, of `{ ...o }` (`record_literal.rs`).
    spread_any_sym => lang_hooks_proxy, "spreadAnySym", sig((&mut Record(string, any), &any, &string, symbol) -> void);
    /// The symbol keys the source of `o` has, of `{ ...o }` of an object converted from it.
    spread_any_source => lang_hooks_proxy, "spreadAnySource", sig((&mut Record(string, any), &any) -> void);
    /// The object whose type names the symbols a proxy lists as its target's, `undefined` for none.
    proxy_symbol_holder => lang_proxy_traps, "proxySymbolHolder", sig((&any) -> any);
    /// `spread_any_sym` of `{ a, ...rest }`: into the rest's object.
    rest_any_sym => lang_hooks_proxy, "restAnySym", sig((&any, &any, &string, symbol) -> void);
    /// `rest_any` in a program that loads `Proxy`.
    rest_any_proxy => lang_hooks_proxy, "restAnyProxy", sig((move any, &any) -> any);
}

#[macro_use]
mod keys;
pub use keys::{is_registered, Key, KEYS};
mod scheduler;
pub use scheduler::{SCHED_EXTERNS, SCHED_UNREF_DUE};
mod lookup;
pub use lookup::{find, is_lowered};
mod fault_variants;
mod on_demand;
pub mod prebuilt;
mod range_faults;
mod text_faults;
pub use fault_variants::{fault_variant, refused_trap, FAULT_VARIANTS};
pub use on_demand::*;
pub use range_faults::{literal_passes, range_fault, RangeFault, RANGE_FAULTS};
pub use text_faults::{is_json_fault, is_text_fault, TEXT_FAULTS};

#[cfg(test)]
#[path = "std_hooks_tests.rs"]
mod tests;
