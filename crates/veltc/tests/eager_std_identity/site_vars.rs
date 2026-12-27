//! Error-set variables change nothing but the cost (#2590, `velt_sema::throws::vars`): every
//! golden that mentions `Promise` or `async`, a sample of those that report errors or warnings
//! ([`reports`]), and every program in `site_vars_identity/`, built
//! with `--emit vir` with the variables and with `VELT_NO_SITE_VARS=1` (the sets found by checking
//! the program again), gives the same VIR and warnings, or fails with the same diagnostics, and
//! the check with the variables of a program that builds takes no more rounds than the one
//! without (one that fails at most one more: it is checked again without variables, for its
//! diagnostics). A program that fails reports no error that the check with variables did not
//! report before it was checked again (`VELT_SITE_VARS_FIRST`): that check again can be wrong
//! where a check without variables is. The programs in [`KNOWN`] are compared too, and must
//! differ as recorded: one that no longer differs leaves the list, and one that differs
//! otherwise is looked at again.
//!
//! Long, a part of `eager_std_identity`, which `cargo xtask affected` runs with `--ignored`. As
//! that test does, it compares one program in [`SAMPLE_ONE_IN`] unless `VELT_VIR_IDENTITY=all`.

use super::{no_window, test_dir};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Programs that differ with and without variables, or take more rounds with them, before
/// #2590 too (function types written without `throws`): #2602. Each with how it differs, which
/// the test checks: the side that builds, the first function or layout whose VIR differs, the
/// first diagnostic message that differs (nothing that depends on the OS).
const KNOWN: &[(&str, Kind)] = &[
    // A function given to a `() => Promise<string>` parameter through `any` may reject with
    // anything (`Ctx::seed_dynamic_rejection`). A check without variables does not see it when
    // no function of the program throws, so it has the narrower promise type and no wrapper
    // that gives a promise the other error type: #5593.
    (
        "golden/lang/any_call_defaults_shapes.velt",
        Kind::Vir("fn wrapper env"),
    ),
    // The same VIR, found a round later: #5593.
    ("golden/lang/any_call_in_typed_closure.velt", Kind::Rounds),
    // What the `async` arrow rejects with grows the set of a `Promise<number>` in a union, which
    // no variable stands for: the check with variables finds it and hands it to one without
    // (`FnSites::fallback`), a round later. The same VIR.
    ("golden/lang/any_call_union_result_arg.velt", Kind::Rounds),
    // The two object types whose `next` is read through `any` are met in the other order, so
    // the arms of that read are too. The same types, tests and output (#2602).
    (
        "golden/lang/any_literal_chain.velt",
        Kind::Vir("_Ganyunbox_116_7b_20next_3a_20dyn_20std_2fprelude_2fdynamic_3a_3aany_3b_20step_3a_20fn_28_29_20_3d_3e_20f64_20throws_20never_20_7d"),
    ),
    // Functions held as `any` become a type whose method returns a promise: with variables, that
    // promise may reject with anything, without them with nothing, so the layouts come in another
    // order (#2602; the output is the same).
    (
        "golden/lang/any_method_named_record.velt",
        Kind::Vir("Result<void, dyn std/prelude/dynamic::any>::Ok"),
    ),
    // The one layout of an object with an `Undo` is named by what the alias stands for, or by
    // the alias: only that name differs.
    (
        "golden/lang/crossing_closure_reported.velt",
        Kind::Vir("{ data: { undo: () => f64 } }"),
    ),
    // With variables a method giving a `Promise<never>` may reject, so it gets a wrapper that
    // gives the interface's promise; without them it can't, and stays as it is. The output is the
    // same.
    (
        "golden/lang/never_promise_in_interface.velt",
        Kind::Vir("VeltFut"),
    ),
    // Without variables the sets take two rounds more, and std's line breaking for an uncaught
    // object comes along; with them it doesn't. The output is the same.
    (
        "golden/lang/rejected_closure_arrow_panics.velt",
        Kind::Vir("option"),
    ),
    // The same VIR, found a round later.
    ("golden/std/catch_panic_then.velt", Kind::Rounds),
    (
        "golden/lang/ctor_value_identity.velt",
        Kind::Vir("{ c: new (f64) => A }"),
    ),
    // The module's state holds a class value once per constructor type it is used at. Without
    // variables one such type throws `Fails`' `RangeError`, so a class is held a second time; with
    // them it throws nothing and is the first one (#2602). The output is the same.
    ("golden/lang/ctor_values.velt", Kind::Vir("tuple")),
    (
        "golden/lang/generator_expression_captures.velt",
        Kind::Rounds,
    ),
    (
        "golden/lang/generator_expression_contextual_type.velt",
        Kind::Rounds,
    ),
    // With variables every function of the alias `Load` may throw what one of them does (the
    // `TypeError` of `plain`); without them those in the array `loads` throw nothing, as only what
    // is stored there counts. The output is the same: #6611.
    (
        "golden/lang/module_async_callback_throws.velt",
        Kind::Vir("Result<Promise<string, std/prelude/errors::Error> | string, std/prelude/errors::TypeError>::Ok"),
    ),
    (
        "golden/lang/throws_fn_type_values.velt",
        Kind::Vir("run::{closure#1} env"),
    ),
    // With variables the set holds `Refused` too; the union's members are in their canonical
    // order (#2958), so the first layout that differs is `Refused`'s.
    (
        "golden/std/catch_panic.velt",
        Kind::Vir("Refused | std/prelude/errors::Error | std/task/panic::PanicError::Refused"),
    ),
    // No promise: `const b: G = a` makes the sets of `F` and `G` one with variables, so the
    // `catch` around `a(1)` may catch an `E2`; without them `F`'s set is `E1` alone, and the
    // `instanceof E2` test is rejected as always false. The same before #2590: #2602.
    ("site_vars_identity/review_u1.velt", Kind::Builds(true)),
    // A store a check without variables misses (an argument after a spread), so its VIR differs,
    // before #2590 too: #2603.
    (
        "site_vars_identity/review_sp5.velt",
        Kind::Vir("main state"),
    ),
    // A check without variables rejects this program: the middleware chain built in a loop
    // stores rejecting promises it does not count (#2602). With variables it builds, and with
    // another error it reports that error alone (the check again adds none).
    ("site_vars_identity/review_pr_p06.velt", Kind::Builds(true)),
    (
        "site_vars_identity/review_pr_p06_error.velt",
        Kind::Diagnostics("error: mismatched types"),
    ),
    // Goldens added later that differ the same way (#2602): with variables, a function type's or
    // a catch's set holds an error the set found without them misses, so a layout or a value's
    // representation differs, the program builds only with them, or needs one more round.
    (
        "golden/lang/const_read_before_initialization_caught.velt",
        Kind::Vir("ReferenceError object"),
    ),
    // The handler's generic `reactive<T>` proxy with a `set` trap (that part alone does it):
    // with variables, the set of a function type written without `throws` grows (std's
    // `set?: (…) => boolean` holding the trap), two rounds after the first check and two after
    // each start without `any` calls; the set found without them misses that error, so no round
    // grows. It fails with the same errors.
    (
        "golden/lang/errors/http_server/http_handler_code_on_write.velt",
        Kind::Rounds,
    ),
    // The promise `run` makes can't reject: with variables that is known, so the handler given to
    // its `catch` stays as it is; without them the handler gets a wrapper that takes any error,
    // and the code to print one comes along. It never runs (the output is the same).
    (
        "golden/lang/fewer_param_hiding_generic_cast.velt",
        Kind::Vir("option"),
    ),
    (
        "golden/lang/generator_default_typed_value.velt",
        Kind::Rounds,
    ),
    // With variables there is one `option` layout more, and the environments of the closures come
    // after it, as the glue of the cycle collector is built last (#2602; the output is the same).
    (
        "golden/lang/any_to_iface_literal_union.velt",
        Kind::Vir("option"),
    ),
    // Record operations of a proxy with a `get` trap that throws an `Error` and an `ownKeys` trap
    // that throws a `TypeError`, in functions stored as types written without `throws`, which take
    // the errors (#5474): with variables a type holds those of its own functions, `Error`; the set
    // found without them holds the `TypeError` of another's too (the output is the same, and a
    // `catch` around a call takes either).
    (
        "golden/lang/proxy_record_throws_nowhere.velt",
        Kind::Vir("Result<OptionU<f64>, std/prelude/errors::Error>::Ok"),
    ),
    // Callbacks of generic functions whose closures throw what a proxy's trap throws, a refused
    // write's `TypeError` or an error of their own (#5474): with variables each function's
    // callback type holds what its own closures throw; the one set found without them holds all
    // three (the output is the same).
    (
        "golden/lang/proxy_trap_error_generic_callbacks.velt",
        Kind::Vir("tuple"),
    ),
    (
        "golden/std/bigint_errors.velt",
        Kind::Vir("std/prelude/errors::Error | std/prelude/errors::RangeError | std/task/panic::PanicError::std/prelude/errors::Error"),
    ),
    // A generic function type whose result is a `Promise<T>` written without `throws` (#4785):
    // its promise site is a method's result, which has no variable (`throws::promise_vars`).
    // With variables, what an async closure stored into it rejects with is its own promise's
    // variable, so `seed_generic_sites` checks the program again with the solved sets written in
    // (`FnSites::fallback`); without them the set is known in the first round (#4831, #4836).
    ("golden/lang/fn_type_decided_rest.velt", Kind::Rounds),
    // With variables the set of a function type written without `throws` grows after the first
    // check, so there is a second one (#2602). The VIR is the same.
    (
        "golden/lang/overload_tried_closure_reused.velt",
        Kind::Rounds,
    ),
    ("golden/lang/generic_fn_values_instances.velt", Kind::Rounds),
    // An object variable `og: { f: () => number }` passed to `tellObject<T>(o: { f: () => T })`
    // after one whose function throws `RangeError` (#4941): with variables, the two sets of
    // `() => number` and `() => T` are one, so `og`'s holds `RangeError`; without them a store
    // flows one way, `og`'s set stays empty and `og` converts through a wrapper (#2602, as
    // `review_u1.velt`; the output is the same).
    (
        "golden/lang/generic_callback_fields_reject.velt",
        Kind::Vir("{ f: () => f64 }"),
    ),
    // `passed()` calls `total(rows: (() => number)[][])` outside a `try` with arrows that throw
    // nothing, after a call inside one with a row that throws `E2` (#4944): with variables,
    // `total`'s parameter is a site of its own and throws `E2`, so `main`'s promise rejects with
    // `E2`; without them, its set also takes the `E1` stored into the other `() => number`
    // arrays of the program, `E1 | E2` (#2602; every error is caught, the output is the same).
    (
        "golden/lang/fn_array_nested_throws.velt",
        Kind::Vir("Result<void, E2>::Ok"),
    ),
    // `sumAsync(fns: (() => Promise<number>)[])` is written without `throws` (#4944): with
    // variables, a `Promise<f64[], Error | RangeError>` is widened to `Promise<f64[], Error>` (its
    // `widen` glue and a `Result<f64[], Error>` exist only then), and the layouts come in another
    // order, `Error | RangeError`'s later (#2602, as above; every error is caught, the output is
    // the same both ways).
    (
        "golden/lang/fn_array_throws.velt",
        Kind::Vir("spreadAsync::{closure#4} env"),
    ),
    // Closures in object and array arguments are `() => number`, written without `throws`, and one
    // of them calls `reduce`, which can throw a `TypeError`: with variables only that one's type
    // holds it; without them the others' types do too, so there are more layouts (#2602; the
    // output is the same).
    (
        "golden/lang/closure_in_literal_argument.velt",
        Kind::Vir("fns::{closure#2} env"),
    ),
    // An `any` cast to an interface whose generic method takes an object of arms
    // (`match<R>(arms: Arms<T, R>)`), one of which throws: without variables, the types of some
    // of the arms' literals are there twice, so their layouts and glue are too (#2602; the output
    // is the same).
    (
        "golden/lang/any_to_iface_generic_method.velt",
        Kind::Vir("{ cause?: unknown }"),
    ),
    // A class field `f: (() => Promise<i64>) | null` written without `throws`, given async
    // closures (#2438): with variables, what they reject with is solved in a second check, as
    // for `fn_type_decided_rest` above; without them it is known in the first (#2602). The VIR
    // is the same.
    ("golden/lang/lock_walk_budget_finds.velt", Kind::Rounds),
    // Callbacks passed through `any` to functions whose parameters are function types written
    // without `throws`, one of them returning a promise: with variables, what a conversion's
    // closure throws is solved in one more check (#2602). One round however many such callbacks
    // there are (4 against 3 with 1, 5, 20 and 40 of them). The VIR is the same.
    ("golden/lang/any_callback_params.velt", Kind::Rounds),
    // Promises held as `any` that a program stores as a `Promise<number>` where no site is known
    // (#5489): without variables a promise that rejects with `unknown` is made too, so there are
    // more layouts (#2602; every rejection is caught, the output is the same).
    (
        "golden/lang/any_promise_typed_places.velt",
        Kind::Vir("cx"),
    ),
    // Object types with a function field, written more than once: with variables each has one of
    // its own, so `JSON.stringify` has a writer for each, where those without errors are one type
    // without them. `main` calls functions of other numbers (#2602; the output is the same).
    (
        "golden/std/json_function_members.velt",
        Kind::Vir("_V4main"),
    ),
    // The programs below are #6635's: with variables each prints what Node prints, and without them
    // too, but for `any_held_promises_kept.velt`.
    //
    // The reason of `Promise.all([after(1), bad(2)])` is a union with a variable for the errors of
    // `after`, which has none. The one arm left of a `match` over it holds the value once more; a
    // check without variables converts it directly.
    (
        "golden/lang/promise_all_reason_any.velt",
        Kind::Vir("_V4mainN17_7bclosure_230_7d"),
    ),
    (
        "golden/lang/promise_reasons_any.velt",
        Kind::Vir("_V4mainN18_7bclosure_2313_7d"),
    ),
    ("golden/lang/promise_all_reason_mixed.velt", Kind::Rounds),
    // Functions that throw nothing (arrows given to `rest(...fs: (() => [T, string])[])`, a
    // function cast to a type with a call signature, one made from an `any`): with variables that
    // is known; without them their type takes what others of its shape throw, or an `any`.
    ("golden/lang/tuple_result_infer.velt", Kind::Vir("tuple")),
    ("golden/lang/callable_any_bound.velt", Kind::Vir("T[]")),
    ("golden/lang/in_on_function_from_any.velt", Kind::Vir("_V6nested")),
    // `P = () => Promise<number>`, which an `async` function that throws `E1` is stored into, beside
    // `Q = () => Promise<number, E1>`: with variables `P`'s promise is known to reject with `E1`.
    (
        "site_vars_identity/review_rv5_c2.velt",
        Kind::Vir("{ g: () => Promise<f64, E1> }"),
    ),
    // A `const` read before it is set, in a closure called in a `try`, as in
    // `const_read_before_initialization_caught.velt` above: without variables the `catch` misses
    // its `ReferenceError`, and the program stops there.
    (
        "golden/lang/any_held_promises_kept.velt",
        Kind::Vir("Result<f64, std/prelude/errors::ReferenceError>::Ok"),
    ),
    // The same for a `let` (#7461).
    (
        "golden/lang/let_in_own_initializer.velt",
        Kind::Vir("Result<string, std/prelude/errors::ReferenceError>::Ok"),
    ),
    // The same VIR, a round later.
    ("golden/lang/any_held_promises_forms.velt", Kind::Rounds),
    // The same VIR and output, a round later.
    (
        "golden/bugs/lower_adapted_closure_kept.velt",
        Kind::Rounds,
    ),
    ("golden/lang/let_promise_assigned_site.velt", Kind::Rounds),
    ("golden/lang/overload_nullable_result.velt", Kind::Rounds),
    ("golden/lang/promise_error_stores.velt", Kind::Rounds),
    ("golden/lang/thrown_union_beside_job.velt", Kind::Rounds),
    ("golden/std/promise_handed_over_rejects.velt", Kind::Rounds),
    ("site_vars_identity/review_b8.velt", Kind::Rounds),
    // With variables each function type and promise has the errors of what is stored in it; without
    // them those of others of its shape too, so there are more layouts, or they come in another
    // order (the output is the same).
    (
        "golden/lang/finally_shared_exits.velt",
        Kind::Vir("Result<f64, std/prelude/errors::Error>::Ok"),
    ),
    // `calls` is a `(() => string)[]` whose closures throw nothing, beside others of that type that
    // throw an `Error`: with variables `calls.map((f) => f())` is known to throw nothing, without
    // them it throws an `Error`, and so does the program's `main`.
    (
        "golden/lang/literal_taken_and_thrown.velt",
        Kind::Vir("main state"),
    ),
    (
        "golden/lang/proxy_record_throws_plain.velt",
        Kind::Vir("{ cause?: unknown }"),
    ),
    (
        "golden/std/http_server/handler_mutex_closure_returns.velt",
        Kind::Vir("std/io/error::IoError | std/net/url/errors::UrlError | std/net/url/errors::UrlError::std/io/error::IoError"),
    ),
    (
        "site_vars_identity/review_sp9.velt",
        Kind::Vir("Result<void, E1>::Ok"),
    ),
    (
        "site_vars_identity/review_sp10.velt",
        Kind::Vir("Result<void, E1>::Ok"),
    ),
    // One round more with variables, to the same VIR (#7271).
    ("golden/lang/bounds_met_by_wider_bounds.velt", Kind::Rounds),
    ("golden/lang/generator_expr_fewer_params.velt", Kind::Rounds),
    ("golden/lang/module_arrow_fewer_fields.velt", Kind::Rounds),
    ("golden/lang/nested_fn_before_local.velt", Kind::Rounds),
    ("golden/lang/object_type_generic_alias_rejects.velt", Kind::Rounds),
    ("golden/lang/object_type_two_places_rejects.velt", Kind::Rounds),
    // `atOnce` throws a `RangeError` at the call, which no promise rejects with: with variables the
    // promise of a `Job` doesn't hold it, without them it does (#2602; the output and the blocks
    // are the same).
    (
        "golden/lang/can_throw_async_beside_sync.velt",
        Kind::Vir("std/prelude/errors::Error | std/prelude/errors::SyntaxError | std/prelude/errors::TypeError::std/prelude/errors::Error"),
    ),
    // `run` is given a function that throws an `Error` at the call: with variables `all`'s array of
    // `() => Promise<T>` holds it too, so the async closures given to `all` are wrapped; without
    // them its type throws nothing (#2602; the output and the blocks are the same).
    (
        "golden/lang/can_throw_sync_promise.velt",
        Kind::Vir("main::{closure#7} env"),
    ),
    // A generator's `finally` calls a function kept in a field: with variables that call may throw,
    // so the loop over it closes it through its return function, which hands an error on; without
    // them it is dropped (#7481; the output and the blocks are the same, also where it throws).
    (
        "golden/lang/iface_generator_calls_field.velt",
        Kind::Vir("_V7_23main"),
    ),
];

/// Where the VIR starts in what [`vir`] returns for a program that builds.
const VIR_MARK: &str = "\n--- vir\n";

/// One program in this many, in the sample.
const SAMPLE_ONE_IN: u64 = 8;

/// Whether the program `name` is in the sample: chosen by a hash of its name, so a new one
/// moves no other in or out.
fn in_sample(name: &str) -> bool {
    name_hash(name).is_multiple_of(SAMPLE_ONE_IN)
}

/// A hash of `name`, the same on every OS.
fn name_hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// One golden that reports errors in this many, besides those with promises: a check that
/// reports anything may be checked again (`throws::vars`), also one without sites.
const ERRORS_ONE_IN: u64 = 4;

/// Does the golden `p` report something: errors (a `.err` file), or warnings (in its
/// `.stderr`)? Those with errors are taken one in [`ERRORS_ONE_IN`], by name.
fn reports(p: &Path, name: &str) -> bool {
    let warns =
        std::fs::read_to_string(p.with_extension("stderr")).is_ok_and(|s| s.contains("warning"));
    let errs = p.with_extension("err").exists() && name_hash(name) % ERRORS_ONE_IN == 1;
    warns || errs
}

/// The `.velt` files under `dir` that mention `Promise` or `async`, or report something
/// ([`reports`]) (`all`: every one).
fn programs(dir: &Path, all: bool, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            programs(&p, all, out);
        } else if name.ends_with(".velt") && !name.starts_with('_') && name != "package.velt" {
            let src = std::fs::read_to_string(&p).unwrap_or_default();
            if all || src.contains("Promise") || src.contains("async") || reports(&p, &name) {
                out.push(p);
            }
        }
    }
}

/// `--emit vir` of `file`: whether it built, what it reported (without the timing lines) and the
/// VIR when it built, and how many rounds the check took.
fn vir(file: &Path, home: &Path, mode: Mode) -> (bool, String, usize) {
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build")
        .arg(file)
        .args(["--emit", "vir"])
        .current_dir(file.parent().unwrap())
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_SEMA_TIMINGS", "1");
    c.env_remove("VELT_NO_SITE_VARS")
        .env_remove("VELT_SITE_VARS_FIRST");
    match mode {
        Mode::Vars => {}
        Mode::NoVars => drop(c.env("VELT_NO_SITE_VARS", "1")),
        Mode::FirstCheck => drop(c.env("VELT_SITE_VARS_FIRST", "1")),
    }
    let out = c.output().unwrap();
    // Diagnostics name the file by its path: by its name alone, the same on every machine.
    let dir = file.parent().unwrap().to_string_lossy().into_owned();
    let local = |s: &[u8]| {
        let s = String::from_utf8_lossy(s).into_owned();
        s.replace(&format!("{dir}/"), "")
            .replace(&format!("{dir}\\"), "")
    };
    let err = local(&out.stderr);
    // `velt-sema:   round: first   1.2 ms  x1`: the totals, one line per kind of round.
    let rounds = (err.lines())
        .filter(|l| l.starts_with("velt-sema:   round: "))
        .filter_map(|l| {
            l.rsplit_once(" x")
                .and_then(|(_, n)| n.trim().parse::<usize>().ok())
        })
        .sum();
    let reported: Vec<&str> = err
        .lines()
        .filter(|l| !l.starts_with("velt-sema:"))
        .collect();
    // What it reported: the diagnostics of a failed build, the warnings of one that built.
    let mut text = reported.join("\n");
    if out.status.success() {
        text.push_str(VIR_MARK);
        text.push_str(&local(&out.stdout));
    }
    (out.status.success(), text, rounds)
}

/// How [`vir`] checks a program.
#[derive(Clone, Copy)]
enum Mode {
    /// With error-set variables.
    Vars,
    /// Without them (`VELT_NO_SITE_VARS`).
    NoVars,
    /// With them, its diagnostics as the first check reports them, not checked again
    /// (`VELT_SITE_VARS_FIRST`).
    FirstCheck,
}

/// How a program differs with and without variables, as [`KNOWN`] records it: nothing that
/// depends on the OS (paths, `agg#` numbers, line text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// It builds with variables only (`true`), or without them only.
    Builds(bool),
    /// Both build, to different VIR: the first difference is in this function (its symbol) or
    /// layout (its name).
    Vir(&'static str),
    /// What it reported differs (the errors of a program that fails, the warnings of one that
    /// builds), first in this message (without its place).
    Diagnostics(&'static str),
    /// It builds (or fails) the same, in more rounds with variables.
    Rounds,
}

/// [`Kind`] with what it names found now.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Builds(bool),
    Vir(String),
    Diagnostics(String),
    Rounds,
    /// A program that fails reports an error the first check with variables did not: never
    /// in [`KNOWN`].
    NewError,
}

impl Found {
    fn is(&self, k: Kind) -> bool {
        match (self, k) {
            (Found::Builds(a), Kind::Builds(b)) => *a == b,
            (Found::Vir(a), Kind::Vir(b)) | (Found::Diagnostics(a), Kind::Diagnostics(b)) => a == b,
            (Found::Rounds, Kind::Rounds) => true,
            _ => false,
        }
    }
}

/// Where VIR line `i` of `lines` is: the symbol of the function it is in, else the name of the
/// layout it is, else the line without numbers.
fn vir_place(lines: &[&str], i: usize) -> String {
    let after_id = |l: &str| {
        l.split_once(' ')
            .map_or(String::new(), |(_, r)| r.to_string())
    };
    if let Some(f) = lines[..=i].iter().rev().find(|l| l.starts_with("fn#")) {
        let head = f.split('(').next().unwrap_or(f);
        return head.rsplit(' ').next().unwrap_or(head).to_string();
    }
    let l = lines[i];
    match l.starts_with("agg#") {
        true => after_id(l).split(" size=").next().unwrap_or("").to_string(),
        false => l.chars().filter(|c| !c.is_ascii_digit()).collect(),
    }
}

/// A diagnostic line without its place (`file:1:2: error: m` is `error: m`).
fn diagnostic_text(l: &str) -> String {
    let t = l.trim();
    ["error: ", "warning: "]
        .iter()
        .find_map(|k| t.find(k).map(|i| t[i..].to_string()))
        .unwrap_or_else(|| t.to_string())
}

/// The places (`file:line:col`) of the errors in what [`vir`] reported.
fn error_places(text: &str) -> Vec<&str> {
    (text.lines())
        .filter_map(|l| l.split_once(": error: ").map(|(at, _)| at))
        .collect()
}

/// How `file` differs with and without variables, if it does: what it is, and the text.
fn differs(file: &Path, home: &Path, built: &AtomicUsize) -> Option<(Found, String)> {
    let (vars_ok, with, rounds) = vir(file, home, Mode::Vars);
    let (plain_ok, without, plain_rounds) = vir(file, home, Mode::NoVars);
    if vars_ok && plain_ok {
        built.fetch_add(1, Ordering::Relaxed);
    }
    // A program that fails reports no error the check with variables did not (the check
    // again, without them, can be wrong where a check without variables is: #2602).
    if !vars_ok {
        let (_, first, _) = vir(file, home, Mode::FirstCheck);
        let before = error_places(&first);
        if let Some(at) = error_places(&with)
            .into_iter()
            .find(|at| !before.contains(at))
        {
            let why = format!("{at}: an error the check with variables did not report");
            return Some((Found::NewError, why));
        }
    }
    if vars_ok != plain_ok {
        let why = format!("builds with variables: {vars_ok}; without: {plain_ok}");
        return Some((Found::Builds(vars_ok), why));
    }
    if with != without {
        let (w, o): (Vec<&str>, Vec<&str>) = (with.lines().collect(), without.lines().collect());
        let i = (0..w.len().max(o.len()))
            .find(|&i| w.get(i) != o.get(i))
            .unwrap_or(0);
        let why = format!(
            "with variables: {}\n  without: {}",
            w.get(i).unwrap_or(&""),
            o.get(i).unwrap_or(&"")
        );
        let vir_of = |t: &str| t.split_once(VIR_MARK).map(|(_, v)| v.to_string());
        let found = match (vir_of(&with), vir_of(&without)) {
            (Some(a), Some(b)) if a != b => {
                let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
                let j = (0..a.len().min(b.len())).find(|&j| a[j] != b[j]);
                let (lines, j) = match j {
                    Some(j) => (&a, j),
                    None if a.len() > b.len() => (&a, b.len()),
                    None => (&b, a.len().min(b.len().saturating_sub(1))),
                };
                Found::Vir(vir_place(lines, j))
            }
            _ => Found::Diagnostics(diagnostic_text(w.get(i).or(o.get(i)).unwrap_or(&""))),
        };
        return Some((found, why));
    }
    // One that fails may take one more, checked again without variables for its diagnostics.
    let allowed = plain_rounds + usize::from(!vars_ok);
    (rounds > allowed).then(|| {
        let why = format!("{rounds} rounds with variables, {plain_rounds} without");
        (Found::Rounds, why)
    })
}

#[test]
#[ignore = "builds the goldens with `Promise` twice:`cargo xtask check` runs it with the identity above"]
fn programs_with_promises_are_the_same_with_and_without_error_set_variables() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let root = tests.join("../../../tests");
    let mut files = vec![];
    programs(&root.join("golden"), false, &mut files);
    programs(&tests.join("site_vars_identity"), true, &mut files);
    files.sort();
    let name_of = |p: &Path| -> String {
        let name = match p.strip_prefix(&root) {
            Ok(n) => n.to_path_buf(),
            Err(_) => p.strip_prefix(&tests).unwrap_or(p).to_path_buf(),
        };
        name.to_string_lossy().replace('\\', "/")
    };
    assert!(files.len() > 900, "{} programs", files.len());
    if let Some(f) = std::env::var_os("VELT_GOLDEN") {
        let f = f.to_string_lossy().into_owned();
        files.retain(|p| p.to_string_lossy().contains(&f));
    }
    let filtered = std::env::var_os("VELT_GOLDEN").is_some();
    let sample = !super::every_golden();
    if sample {
        files.retain(|p| in_sample(&name_of(p)));
        eprintln!("the sample: {} programs", files.len());
    }
    let shards = super::keep_shard(&mut files);
    let next = AtomicUsize::new(0);
    let built = AtomicUsize::new(0);
    let found = Mutex::new(vec![]);
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let home = test_dir::TestDir::new();
    std::thread::scope(|s| {
        for w in 0..workers {
            let (next, built, found, files) = (&next, &built, &found, &files);
            let home = home.path().join(w.to_string());
            let name_of = &name_of;
            s.spawn(move || {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let name = name_of(file);
                    let known = KNOWN.iter().find(|(n, _)| *n == name).map(|(_, k)| *k);
                    let why = match (differs(file, &home, built), known) {
                        (Some((_, why)), None) => why,
                        (None, Some(_)) => {
                            "is the same with and without variables now: remove it from `KNOWN`"
                                .into()
                        }
                        (Some((found, why)), Some(was)) if !found.is(was) => format!(
                            "differs otherwise than `KNOWN` says ({was:?}): {found:?}\n  {why}"
                        ),
                        _ => continue,
                    };
                    found.lock().unwrap().push((name, why));
                }
            });
        }
    });
    let built = built.into_inner();
    assert!(
        filtered || built > if sample { 80 } else { 700 } / shards,
        "only {built} of {} programs built",
        files.len()
    );
    let mut found = found.into_inner().unwrap();
    found.sort();
    let listed: Vec<String> = found
        .iter()
        .map(|(n, why)| format!("{n}\n  {why}"))
        .collect();
    assert!(
        listed.is_empty(),
        "{} programs differ with and without error-set variables:\n{}",
        listed.len(),
        listed.join("\n")
    );
}
