//! Semantic analysis scales linearly with program size. Programs are generated from
//! `bench/compile/unit.tmpl` (the compile-time benchmark's units: two classes, one overriding
//! the other's method, a struct implementing a shared interface, a function that modifies its
//! array param and one that calls down a chain of such functions), so every pass sees many
//! definitions, impls of one interface, vtables and call chains that modification inference
//! must propagate through. The fast test runs in CI; `cargo test -p velt_sema --release --test
//! scaling -- --ignored --nocapture` runs the N = 100 / 1000 / 5000 sizes. The instantiation
//! checks (record keys, JSON, promise copies, struct tuples), the type searches, the checks of arrows and of
//! expressions and the resolution of exports count their work (`check_work`), which these tests
//! compare between sizes exactly instead of by CPU time, which load on the machine tilts (#1502).
//! Only `sema_time_grows_linearly`, which guards every pass at once, measures CPU time.

mod common;
#[path = "scaling/concat_operands.rs"]
mod concat_operands;
#[path = "scaling/locked_generators.rs"]
mod locked_generators;
#[path = "scaling/promise_tuples.rs"]
mod promise_tuples;
#[path = "scaling/stringify_args.rs"]
mod stringify_args;
#[path = "scaling/struct_tuples.rs"]
mod struct_tuples;

use std::sync::{Mutex, MutexGuard};

use common::hir_walk::func;
use common::process_work;
use common::programs::{err_src, load_src, load_src_at, ok_src, repo_root, Loaded};
use struct_tuples::{any_wrappers, growing_source, implementations};
use velt_sema::hir::PassMode;
use velt_sema::{check_work, instantiation_work, InstantiationWork};

/// `n` generated units; `g{i}` calls `g{i-1}` except for every `chain`-th unit, which modifies
/// the array itself (so the modification travels up `chain` calls).
fn generated_program(n: usize, chain: usize) -> String {
    let path = repo_root().join("bench/compile/unit.tmpl");
    let unit = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
        .replace("\r\n", "\n");
    let mut out = String::from("interface Scorer {\n  score(x: i64): i64;\n}\n\n");
    for i in 0..n {
        let link = match i % chain {
            0 => "  xs.push(1);\n  const r = 0;".to_string(),
            _ => format!("  const r = g{p}(xs, new Base{p}(0));", p = i - 1),
        };
        out += &unit
            .replace("@CHAIN@", &link)
            .replace("@I@", &i.to_string());
    }
    out += "function main() {\n  const xs: i64[] = [];\n";
    for i in 0..n {
        out += &format!("  f{i}(new Sub{i}({i}, 1.0), xs, \"s\");\n");
    }
    out + "}\n"
}

/// `n` generic functions, each calling the next one, so a requirement found in the last one
/// travels up the whole chain against definition order: a round over every function per call
/// level would be quadratic. The record-key and JSON requirements come from `JSON.parse` of a
/// `Record<K, i64>`, the promise-copy one from `xs.at(0)`, which copies a `T`, the struct-tuple
/// one from a `Held<T>`.
fn generic_chains(n: usize) -> String {
    let mut out = String::from("struct Held<T> {\n  v: T;\n  n: number;\n}\n");
    for i in 0..n {
        let (keys, first) = match i + 1 < n {
            true => (format!("k{}<K>(s)", i + 1), format!("p{}<T>(xs)", i + 1)),
            false => (
                "Object.keys(JSON.parse<Record<K, i64>>(s)).length".to_string(),
                "xs.at(0)".to_string(),
            ),
        };
        let held = match i + 1 < n {
            true => format!("return h{}<T>(x);", i + 1),
            false => "const h: Held<T> = { v: x, n: 1 };\n  return h.n;".to_string(),
        };
        out += &format!(
            "function k{i}<K>(s: string): number {{\n  return {keys};\n}}\n\
             function p{i}<T>(xs: T[]): T | undefined {{\n  return {first};\n}}\n\
             function h{i}<T>(x: T): number {{\n  {held}\n}}\n"
        );
    }
    out + "function main() {\n  k0<string>(\"{}\");\n  p0<i64>([1]);\n  h0<i64>(1);\n}\n"
}

/// A type graph whose types share parts: `N{k}` holds two `N{k-1}`, so `N{n-1}` has 2^n paths
/// to the `Record` in `N0`, while it has only `n` types. The record-key check walks the types a
/// function mentions, and reading `v` of the union `U` asks whether `N{n-1}` owns a resource.
fn shared_type_graph(n: usize) -> String {
    let mut out = String::from("interface N0 {\n  r: Record<string, number>;\n}\n");
    for k in 1..n {
        out += &format!("interface N{k} {{\n  a: N{p};\n  b: N{p};\n}}\n", p = k - 1);
    }
    let top = format!("N{}", n - 1);
    out += &format!("type U = {{ kind: \"a\"; v: {top} }} | {{ kind: \"b\"; v: {top} }};\n");
    out += &format!("function pick(u: U): {top} {{\n  return u.v;\n}}\n");
    out + &format!(
        "function main() {{\n  const v: {top} | null = null;\n  console.log(v === null);\n}}\n"
    )
}

/// Arrows nested `depth` deep, each passed where a union of function types is expected and
/// using the parameter of the arrow around it, so each try of an enclosing arrow gives the
/// nested one another type to see (#859).
fn nested_trials(depth: usize) -> String {
    let mut call = "1".to_string();
    for k in (1..=depth).rev() {
        call = format!(
            "run((x{k}) => {{\n  const u = x{p};\n  const r = {call};\n  const s: string = x{k};\n  return r;\n}})",
            p = k - 1
        );
    }
    "type H = ((x: number) => number) | ((x: string) => number);\n\
     function run(h: H): number {\n  return 1;\n}\n\
     function main() {\n  const x0 = \"s\";\n"
        .to_string()
        + &format!("  console.log({call});\n}}\n")
}

/// A package of `n` modules behind barrels, as sigx's packages are: `index` re-exports every
/// module (`export *`), `left` and `right` re-export `index`, `pkg` re-exports both, and the root
/// imports every name of `pkg` by name. Each import once walked the barrels again and rebuilt
/// `pkg`'s whole export list.
fn barrel_package(n: usize) -> Loaded {
    let dir = std::env::temp_dir().join(format!("velt-barrels-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write =
        |name: &str, src: &str| std::fs::write(dir.join(format!("{name}.velt")), src).unwrap();
    let mut index = String::new();
    for i in 0..n {
        write(
            &format!("m{i}"),
            &format!("export function f{i}(): i64 {{\n  return {i};\n}}\n"),
        );
        index += &format!("export * from \"./m{i}\";\n");
    }
    write("index", &index);
    write("left", "export * from \"./index\";\n");
    write("right", "export * from \"./index\";\n");
    write(
        "pkg",
        "export * from \"./left\";\nexport * from \"./right\";\n",
    );
    let names: Vec<String> = (0..n).map(|i| format!("f{i}")).collect();
    let mut main = format!("import {{ {} }} from \"./pkg\";\n", names.join(", "));
    main += "function main() {\n  let s: i64 = 0;\n";
    for i in 0..n {
        main += &format!("  s += f{i}();\n");
    }
    main += "  console.log(s);\n}\n";
    // The loader reads every module now: the directory is not needed after.
    let loaded = load_src_at(&dir.join("main.velt"), &main);
    let _ = std::fs::remove_dir_all(&dir);
    loaded
}

/// The tests of this file run one at a time: `sema_cost` reads the process's CPU clock and the
/// work counters count every check in the process, which would count another test's work too.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The CPU work of one `check` (parsing excluded), in [`process_work`] units: CPU time, not
/// wall-clock time, which on a loaded machine mostly measures waiting for a core.
fn sema_cost(loaded: &Loaded) -> u64 {
    let start = process_work::now();
    let (program, diags) = loaded.check();
    let cost = process_work::now() - start;
    assert!(program.is_some(), "{}", loaded.render(&diags));
    cost
}

/// Sema cost per unit, measured as the slope between consecutive sizes, must not grow by more
/// than `slack`× from the first slope (`sizes[0]` to `sizes[1]`) to each later one. A slope
/// between two non-empty programs leaves out the cost every program pays (setting up, the
/// prelude), which is most of a small program's and once made the per-unit cost at the smallest
/// size mostly noise (#1339). Sizes are measured interleaved, best of `ROUNDS` each, so what load
/// still shows in CPU time (cache and frequency effects of other processes) hits every size alike
/// instead of one of them.
fn assert_linear(sizes: &[usize], chain: impl Fn(usize) -> usize, slack: f64) {
    assert_slopes(sizes, |n| generated_program(n, chain(n)), slack);
}

/// [`assert_linear`] for the programs `program` generates.
fn assert_slopes(sizes: &[usize], program: impl Fn(usize) -> String, slack: f64) {
    // A shared CI runner can slow one size's measurements enough to tilt a slope past the
    // slack. A pass that really grows faster than linearly fails every attempt, so the test
    // measures again, up to `ATTEMPTS` times, before it fails.
    const ATTEMPTS: usize = 3;
    assert!(
        sizes.len() >= 3,
        "ICE: assert_linear needs three sizes for two slopes"
    );
    // Before loading: parsing the programs is work on the process's clock too.
    let _serial = serial();
    let programs: Vec<Loaded> = sizes.iter().map(|&n| load_src(&program(n))).collect();
    let mut failure = String::new();
    for attempt in 1..=ATTEMPTS {
        match linear_slopes(sizes, &programs, slack) {
            Ok(()) => return,
            Err(e) => {
                eprintln!("attempt {attempt} of {ATTEMPTS}: {e}");
                failure = e;
            }
        }
    }
    panic!("{failure}");
}

/// One measurement for [`assert_linear`]: each size's best sema cost of `ROUNDS`, then the
/// slopes between consecutive sizes, each later one under `slack`× the first.
fn linear_slopes(sizes: &[usize], programs: &[Loaded], slack: f64) -> Result<(), String> {
    const ROUNDS: usize = 7;
    let mut best = vec![u64::MAX; programs.len()];
    for _ in 0..ROUNDS {
        for (b, p) in best.iter_mut().zip(programs) {
            *b = (*b).min(sema_cost(p));
        }
    }
    for (&n, &c) in sizes.iter().zip(&best) {
        eprintln!("N = {n:>5}: cost {c:>12}");
    }
    slopes_within(sizes, &best, slack)
}

/// The slopes of `cost` between consecutive `sizes`, each later one under `slack`× the first.
fn slopes_within(sizes: &[usize], cost: &[u64], slack: f64) -> Result<(), String> {
    let slopes: Vec<f64> = (1..sizes.len())
        .map(|i| (cost[i] as f64 - cost[i - 1] as f64).max(0.0) / (sizes[i] - sizes[i - 1]) as f64)
        .collect();
    if slopes[0] <= 0.0 {
        return Err(format!(
            "sema cost did not grow from N = {} to {}: the measurement is broken",
            sizes[0], sizes[1],
        ));
    }
    for (i, s) in slopes.iter().enumerate().skip(1) {
        if *s >= slack * slopes[0] {
            return Err(format!(
                "sema cost per unit grew from {:.0} (N = {} to {}) to {:.0} (N = {} to {})",
                slopes[0],
                sizes[0],
                sizes[1],
                s,
                sizes[i],
                sizes[i + 1],
            ));
        }
    }
    Ok(())
}

/// The work `counters` count during one `check` of `loaded`.
fn counted_work<const K: usize>(loaded: &Loaded, counters: &impl Fn() -> [u64; K]) -> [u64; K] {
    let start = counters();
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    let end = counters();
    std::array::from_fn(|i| end[i] - start[i])
}

/// The instantiation checks' counters.
fn instantiation_counters() -> [u64; 4] {
    let InstantiationWork {
        record_keys,
        json,
        promise_copies,
        struct_tuples,
    } = instantiation_work();
    [record_keys, json, promise_copies, struct_tuples]
}

/// Each instantiation check's work per unit (above an empty program's) must not grow by more
/// than `slack`× from `sizes[0]` to each larger size. The work is counted, so the comparison is
/// exact: a check that revisits every function per round of its fixed point, or scans every
/// impl per class type, grows by the size ratio per unit and fails.
fn assert_linear_work(sizes: &[usize], program: impl Fn(usize) -> String, slack: f64) {
    let names = ["record_keys", "json", "promise_copies", "struct_tuples"];
    let load = |n| load_src(&program(n));
    assert_linear_counted(sizes, load, names, instantiation_counters, slack);
}

/// [`assert_linear_work`] for the work `counters` count (named `names`) in the programs `load`
/// loads.
fn assert_linear_counted<const K: usize>(
    sizes: &[usize],
    load: impl Fn(usize) -> Loaded,
    names: [&str; K],
    counters: impl Fn() -> [u64; K],
    slack: f64,
) {
    let failed = nonlinear_counted(sizes, load, names, counters, slack);
    assert!(
        failed.is_empty(),
        "{}",
        failed.join(
            "
"
        )
    );
}

/// What [`assert_linear_counted`] asserts: each way the work grew too fast.
fn nonlinear_counted<const K: usize>(
    sizes: &[usize],
    load: impl Fn(usize) -> Loaded,
    names: [&str; K],
    counters: impl Fn() -> [u64; K],
    slack: f64,
) -> Vec<String> {
    let _serial = serial();
    let empty = counted_work(&load_src("function main() {}"), &counters);
    let per_unit: Vec<[f64; K]> = sizes
        .iter()
        .map(|&n| {
            let work = counted_work(&load(n), &counters);
            eprintln!("N = {n:>5}: work {work:?} (empty program {empty:?})");
            std::array::from_fn(|i| work[i].saturating_sub(empty[i]) as f64 / n as f64)
        })
        .collect();
    let mut failed = vec![];
    for (n, u) in sizes.iter().zip(&per_unit).skip(1) {
        for (i, name) in names.iter().enumerate() {
            if u[i] > slack * per_unit[0][i] {
                failed.push(format!(
                    "{name}: work per unit grew from {:.1} (N = {}) to {:.1} (N = {n})",
                    per_unit[0][i], sizes[0], u[i],
                ));
            }
        }
    }
    failed
}

#[test]
fn instantiation_work_grows_linearly() {
    // 8× the units: quadratic growth would be 8× per unit.
    assert_linear_work(&[100, 800], |n| generated_program(n, 8), 1.5);
    assert_linear_work(&[100, 800], |n| generated_program(n, n), 1.5);
    assert_linear_work(&[100, 800], generic_chains, 1.5);
    assert_linear_work(&[100, 800], implementations, 1.5);
    assert_linear_work(&[100, 800], growing_source, 1.5);
    // The types reaching `f0` double per level: compared below the depth limit of what's carried.
    assert_linear_work(&[6, 12], any_wrappers, 1.5);
}

/// One test, so the timings don't compete with each other for the CPU.
#[test]
fn sema_time_grows_linearly() {
    // The slope from 100 to 400 units against the one from 400 to 1600: purely quadratic growth
    // makes the second about 4× the first, and less when the quadratic part is small next to
    // linear work (an all-pairs loop over the prelude's functions as well as the program's). The
    // first slope spans 300 units, so it is well above the noise of two measurements; 2× leaves
    // room for cache effects.
    assert_linear(&[100, 400, 1600], |_| 8, 2.0);
    // One chain through the whole program: modification inference must not take a round over
    // every body per call level.
    assert_linear(&[100, 400, 1600], |n| n, 2.0);
}

/// Walks over a type graph whose types share parts (`known::owns_resource`, the record keys)
/// visit each type once, not each path (#859): `N` types with 2^N paths. The type searches stop
/// 32 levels down, so they are compared below that depth, where a walk by path costs 2^N: per
/// unit 2^8 / 8 at N = 8 against 2^20 / 20 at N = 20. They are compared first: a walk by path
/// does not finish at the record-key sizes.
#[test]
fn shared_type_graphs_are_walked_by_type() {
    let search = || [check_work().type_search];
    let load = |n| load_src(&shared_type_graph(n));
    assert_linear_counted(&[8, 20], load, ["type_search"], search, 1.5);
    assert_linear_work(&[100, 800], shared_type_graph, 1.5);
}

/// `n` classes that refer to each other, each holding the next two, and a write that makes the
/// program's replaced-holder check run: its walk over the types has a number of simple paths that
/// grows by about 1.6 times per class.
fn connected_classes(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        let (a, b) = ((i + 1) % n, (i + 2) % n);
        out += &format!("class C{i} {{ a?: C{a}; b?: C{b}; }}\n");
    }
    out += "function main() {\n  const h = { i: { n: 1 } };\n  h.i.n = 2;\n";
    for i in 0..n {
        out += &format!("  const c{i} = new C{i}();\n");
    }
    out + "}\n"
}

#[test]
fn connected_classes_are_walked_once_per_walk() {
    let _serial = serial();
    let work = |n: usize| {
        let start = check_work().type_search;
        let loaded = load_src(&connected_classes(n));
        let (program, diags) = loaded.check();
        assert!(program.is_some(), "{}", loaded.render(&diags));
        check_work().type_search - start
    };
    let (small, large) = (work(12), work(24));
    eprintln!("type_search: {small} at 12 classes, {large} at 24");
    // One walk per class at most: 4 times the work is quadratic, and 1.6^12 is about 280 times.
    assert!(large < small * 8, "{small} at 12 classes, {large} at 24");
}

/// `n` interfaces `T{i}` and a type holding one of each, then `last`: a type far wider than a
/// walk over the type graph visits in a real program.
fn wide_holder(n: usize, generic: &str, last: &str) -> String {
    let mut out = String::new();
    for i in 0..n {
        out += &format!("interface T{i} {{\n  v: number;\n}}\n");
    }
    out += &format!("interface Holder{generic} {{\n");
    for i in 0..n {
        out += &format!("  p{i}: T{i};\n");
    }
    out + &format!("  {last};\n}}\n")
}

/// The walks over the type graph search a wide type completely: only depth (and the nesting of
/// generic types) limits them, not the number of types (#859).
#[test]
fn wide_types_are_searched_completely() {
    let _serial = serial();
    // The promise after 4100 other fields still makes reading `h` of the union a copy of a
    // value that owns one (`known::owns_resource`).
    let src = wide_holder(4100, "", "res: Promise<number>")
        + "interface A {\n  kind: \"a\";\n  h: Holder;\n}\n\
           interface B {\n  kind: \"b\";\n  h: Holder;\n}\n\
           function take(u: A | B): Holder {\n  return u.h;\n}\n\
           function main() {}\n";
    let e = err_src(&src);
    assert!(
        e.contains("cannot copy `h` of a union value `A | B`"),
        "{e}"
    );
    // The record after them still brings its key into `g`, which `main` instantiates with a
    // key type a record cannot have (`key_groups`).
    let src = wide_holder(4100, "<K>", "r: Record<K, number>")
        + "function g<K>(): number {\n  const h: Holder<K> | null = null;\n  return h === null ? 1 : 2;\n}\n\
           function main() {\n  console.log(g<number>());\n}\n";
    let e = err_src(&src);
    assert!(e.contains("`f64` cannot be a `Record` key"), "{e}");
    assert!(
        e.contains("required because `g` uses it as a `Record` key"),
        "{e}"
    );
}

/// A chain of `n` distinct generic interfaces, each holding the next in one of `wrappers`
/// (taken in turn), the last holding a `Record<K, number>`; `g` uses the first with `K` and
/// `main` instantiates it with `number`, which a record cannot have as a key.
fn wrapped_chain(n: usize, wrappers: &[&str]) -> String {
    let mut out: String = wrappers
        .iter()
        .map(|w| format!("interface {w}<T> {{\n  v: T;\n}}\n"))
        .collect();
    for i in 0..n {
        let w = wrappers[i % wrappers.len()];
        out += &format!("interface C{i}<K> {{\n  b: {w}<C{}<K>>;\n}}\n", i + 1);
    }
    out += &format!("interface C{n}<K> {{\n  r: Record<K, number>;\n}}\n");
    out + "function g<K>(): number {\n  const h: C0<K> | null = null;\n  return h === null ? 1 : 2;\n}\n\
           function main() {\n  console.log(g<number>());\n}\n"
}

/// The record-key walk follows a chain of distinct types through one generic wrapper (or two
/// in turn) to its end, however long: a wrapper whose type arguments don't grow is not a
/// generic type that grows as it recurses (#859).
#[test]
fn chains_through_generic_wrappers_are_walked_to_the_end() {
    let _serial = serial();
    for src in [
        wrapped_chain(70, &["Box"]),
        wrapped_chain(140, &["Box", "Cell"]),
    ] {
        let e = err_src(&src);
        assert!(e.contains("`f64` cannot be a `Record` key"), "{e}");
        assert!(
            e.contains("required because `g` uses it as a `Record` key"),
            "{e}"
        );
    }
}

/// Importing every name of a package through barrels of `export *` costs the same per name
/// at every size: a module's exports are found once, not again for each import. Walking the
/// barrels again per imported name makes the work per module grow with the modules.
#[test]
fn imports_through_barrels_grow_linearly() {
    let exports = || [check_work().exports];
    assert_linear_counted(&[100, 800], barrel_package, ["exports"], exports, 1.5);
}

/// `n` classes with 4 decorators each and a function each, between the two statements of `stmts`
/// when that is given: then the generated `main` spans them all, and comes last among the items.
fn decorated_classes(n: usize, stmts: Option<(&str, &str)>) -> String {
    let (first, last) = stmts.unwrap_or_default();
    let mut out = String::from(
        "declare decorator function policy(p: string): TypeDecorator;\n\
         declare decorator function name(k: string): FieldDecorator;\n\
         declare decorator function tag(t: string): MethodDecorator;\n\
         declare decorator function level(l: i64): ParamDecorator;\n",
    );
    out += first;
    for i in 0..n {
        out += &format!(
            "@policy(\"a\") class C{i} {{\n  @name(\"k\") x: i64 = 0;\n  \
             @tag(\"t\") m(@level(1) a: i64): i64 {{ return a + this.x; }}\n}}\n\
             function f{i}(c: C{i}): i64 {{ return c.m(1); }}\n"
        );
    }
    out += last;
    if stmts.is_none() {
        out += "function main() {}\n";
    }
    out
}

/// One class of `n` decorated methods and `n` decorated fields, whose decorators name a constant
/// that each method's local of its name hides there (so each decorator's lookup searches).
fn decorated_members(n: usize) -> String {
    let mut out = String::from(
        "declare decorator function name(k: string): FieldDecorator;\n\
         declare decorator function tag(t: string): MethodDecorator;\n\
         declare decorator function level(l: i64): ParamDecorator;\n\
         const K = \"k\";\nclass C {\n",
    );
    for i in 0..n {
        out += &format!(
            "  @name(K) x{i}: i64 = {i};\n  \
             @tag(K) m{i}(@level(1) a: i64): i64 {{ const K = a + 1; return K + this.x{i}; }}\n"
        );
    }
    out += "}\nfunction main() {}\n";
    out
}

/// A script of `n` decorated classes, a statement after each; each class's method has a parameter
/// of the name of the decorator's constant.
fn decorated_script(n: usize) -> String {
    let mut out = String::from(
        "declare decorator function policy(p: string): TypeDecorator;\nconst K = \"p\";\n",
    );
    for i in 0..n {
        out += &format!(
            "@policy(K) class C{i} {{ x: i64 = {i}; m(K: i64): i64 {{ return K; }} }}\n\
             console.log(new C{i}().m({i}));\n"
        );
    }
    out
}

/// A module's decorators cost one walk of its scopes and a lookup each: the steps per decorator
/// don't grow with the module, nor with the one scope they are all in (a class of many members,
/// a script's `main` around all its classes).
#[test]
fn decorated_classes_grow_linearly() {
    let steps = || [check_work().decorator_scope_steps];
    let names = ["decorator_scope_steps"];
    let plain = |n| load_src(&decorated_classes(n, None));
    assert_linear_counted(&[100, 800], plain, names, steps, 1.5);
    let script = |n| {
        load_src(&decorated_classes(
            n,
            Some(("console.log(1);\n", "console.log(2);\n")),
        ))
    };
    assert_linear_counted(&[100, 800], script, names, steps, 1.5);
    let members = |n| load_src(&decorated_members(n));
    assert_linear_counted(&[100, 800], members, names, steps, 1.5);
    let statements = |n| load_src(&decorated_script(n));
    assert_linear_counted(&[100, 800], statements, names, steps, 1.5);
}

/// A function holding `n` closures in `const`s, each capturing a number and called once.
fn held_closures(n: usize) -> String {
    let mut out = String::from("function f(x: number): number {\n  let s = 0;\n");
    for i in 0..n {
        out += &format!("  const c{i} = (y: number) => y + x + {i};\n  s += c{i}(1);\n");
    }
    out + "  return s;\n}\nfunction main() {\n  console.log(f(1));\n}\n"
}

/// A function holding `n` closures in `const`s, each borrowing an object and called once.
fn borrowing_closures(n: usize) -> String {
    let mut out = String::from(
        "class Box {\n  v: number = 1;\n}\nfunction f(b: Box): number {\n  let s = 0;\n",
    );
    for i in 0..n {
        out += &format!("  const c{i} = (y: number) => y + b.v + {i};\n  s += c{i}(1);\n");
    }
    out + "  return s;\n}\nfunction main() {\n  console.log(f(new Box()));\n}\n"
}

/// Deciding which `const`-held closures capture by reference walks their function's body once
/// for all of them, not once per closure (and per capture), whether they borrow or copy.
#[test]
fn held_closures_grow_linearly() {
    let steps = || [check_work().local_closure_steps];
    let load = |n| load_src(&held_closures(n));
    assert_linear_counted(&[100, 800], load, ["local_closure_steps"], steps, 1.5);
    let load = |n| load_src(&borrowing_closures(n));
    assert_linear_counted(&[100, 800], load, ["local_closure_steps"], steps, 1.5);
}

/// A function of `n` loops in a row, each with a counter of its own.
fn many_loops(n: usize) -> String {
    let mut out = String::from("function f(n: number): number {\n  let s = 0;\n");
    for i in 0..n {
        out += &format!("  for (let i = 0; i < n; i++) {{ s += i * {i}; }}\n");
    }
    out + "  return s;\n}\nfunction main() {\n  console.log(f(3));\n}\n"
}

/// The move check carries through each loop only what it knows about the function's locals,
/// not an entry per local: each loop adds locals, and a state of all of them per pass over a
/// loop costs the square of the number of loops.
#[test]
fn many_loops_grow_linearly() {
    let steps = || [check_work().move_loop_state];
    let load = |n| load_src(&many_loops(n));
    assert_linear_counted(&[100, 800], load, ["move_loop_state"], steps, 1.5);
}

/// Choosing the member of a union of function types for nested arrows that each use the
/// enclosing arrow's parameter grows polynomially with the nesting, not exponentially (#859).
/// Each try of an arrow checks the arrows nested in it, so the arrows checked are quadratic in
/// the depth: their slope doubles with the depth, and a cubic one would quadruple.
#[test]
fn nested_arrow_trials_grow_polynomially() {
    let sizes = [15, 30, 60];
    let _serial = serial();
    let checks: Vec<u64> = sizes
        .iter()
        .map(|&n| {
            let [c] = counted_work(&load_src(&nested_trials(n)), &|| {
                [check_work().closure_checks]
            });
            eprintln!("depth {n:>3}: {c} arrows checked");
            c
        })
        .collect();
    if let Err(e) = slopes_within(&sizes, &checks, 3.0) {
        panic!("{e}");
    }
}

/// Each shape that tries an argument before checking it, nested `n` deep.
fn nested_argument_trials(n: usize) -> Vec<String> {
    let nest = |head: &str, open: &str, close: &str| {
        format!(
            "{head}\nfunction main() {{\n  {}1{};\n}}\n",
            open.repeat(n),
            close.repeat(n)
        )
    };
    let fold = "function fold<T>(cb: (a: T) => T, init: T): T {\n  return cb(init);\n}";
    let both = "function both<T = string>(f: (x: T) => T): T {\n  return f(1 as any);\n}";
    let sib = "function sib<T>(o: { cb: (x: T) => void; v: T }): T {\n  return o.v;\n}";
    let rest = "function id<T>(f: () => T): T {\n  return f();\n}";
    vec![
        nest(fold, "fold((a: number | string) => ", ", 1)"),
        nest(fold, "fold((a: number | string) => { return ", "; }, 1)"),
        nest("", "[1].reduce((a: number | string, x) => ", ", 0)"),
        nest(both, "both(() => ", ")"),
        nest(sib, "sib({ cb: (x) => {}, v: ", " })"),
        format!(
            "{rest}\nfunction main() {{\n  {}const n = 1;{}\n}}\n",
            "const [h, ...r] = id((): [number, number] => {\n".repeat(n),
            " return [1, 2]; });".repeat(n),
        ),
    ]
}

/// An argument tried before it is checked (`trial_memo`) costs a constant factor per level of
/// nesting: trying it and then checking it, unremembered, doubled the work at each level, and
/// `fold` at 18 levels took 52 s. Trials outside a remembered one still see each level again, so
/// only the arrows are held to linear; a doubling fails either way.
#[test]
fn nested_argument_trials_grow_linearly() {
    let sizes = [4, 8, 16];
    let _serial = serial();
    let programs: Vec<Vec<String>> = sizes.iter().map(|&n| nested_argument_trials(n)).collect();
    for shape in 0..programs[0].len() {
        let checks: Vec<(u64, u64)> = (sizes.iter().zip(&programs))
            .map(|(&n, p)| {
                let [c, t] = counted_work(&load_src(&p[shape]), &|| {
                    [check_work().closure_checks, check_work().memo_trials]
                });
                eprintln!("shape {shape}, depth {n:>2}: {c} arrows checked, {t} trials run");
                (c, t)
            })
            .collect();
        let arrows: Vec<u64> = checks.iter().map(|c| c.0).collect();
        if let Err(e) = slopes_within(&sizes, &arrows, 1.6) {
            panic!("shape {shape}: {e}");
        }
        // Each level's trial runs once: the real check of an enclosing arrow reaches it again,
        // and asking again would still be linear, so the count itself is what is held.
        let trials = checks[2].1 - checks[0].1;
        let levels = (sizes[2] - sizes[0]) as u64;
        assert!(
            trials <= levels,
            "shape {shape}: {trials} trials run for {levels} more levels: an answer wasn't reused"
        );
    }
}

/// An array literal, an object literal and a call of a rest parameter, each holding one chain
/// of `n` additions (`[x + x + ..., ...ys]`), with spreads or (`spread` false) without.
fn spread_chains(n: usize, spread: bool) -> String {
    let chain = vec!["x"; n].join(" + ");
    let (array, object, call) = match spread {
        true => ("...ys", "...o", "...[1]"),
        false => ("1", "a: 1", "1"),
    };
    format!(
        "function g(...xs: number[]): number {{\n  return xs.length;\n}}\n\
         function main() {{\n  let x = 1;\n  const ys = [1];\n  const o = {{ a: 1, b: 2 }};\n  \
         console.log([{chain}, {array}]);\n  console.log({{ {object}, b: {chain} }}.b);\n  \
         console.log(g({chain}, {call}));\n  x = 2;\n  console.log(o.a, ys.length);\n}}\n"
    )
}

/// Whether an operand of a spread literal or call has effects, which decides what is evaluated
/// first, is told by one walk over it, so a long operand costs about what it costs without the
/// spread: telling it once checked the operand again per operator (800 terms took 19 s, 3000
/// over 300 s; `bench/spread_order/chains.sh`). Checking such a chain is not linear in its
/// length by itself, so the test compares the expressions checked with those of the same program
/// without spreads.
#[test]
fn spread_operand_chains_cost_what_they_cost_without_spreads() {
    let _serial = serial();
    let checks = |p: &Loaded| {
        let [c] = counted_work(p, &|| [check_work().expr_checks]);
        c
    };
    for n in [800, 3000] {
        let w = checks(&load_src(&spread_chains(n, true)));
        let wo = checks(&load_src(&spread_chains(n, false)));
        eprintln!("n = {n}: {w} expressions checked with spreads, {wo} without");
        assert!(
            (w as f64) < 1.5 * wo as f64,
            "n = {n}: {w} expressions checked with spreads against {wo} without"
        );
    }
}

#[test]
#[ignore = "slow: generates programs of up to 5000 units (run with --release)"]
fn sema_time_grows_linearly_large() {
    // Slopes 100 to 1000 against 1000 to 5000: purely quadratic growth makes the second about
    // 5.5×.
    assert_linear(&[100, 1000, 5000], |_| 8, 2.0);
    assert_linear(&[100, 1000, 5000], |n| n, 2.0);
    assert_linear_work(&[100, 1000, 5000], |n| generated_program(n, 8), 1.5);
    assert_linear_work(&[100, 1000, 5000], generic_chains, 1.5);
}

/// A modification 1500 calls down still reaches the top (the fixpoint once stopped after 1000
/// rounds, one call level each).
#[test]
fn modification_propagates_up_a_long_call_chain() {
    let _serial = serial();
    let mut src = String::from("function g0(xs: i64[]) {\n  xs.push(1);\n}\n");
    for i in 1..1500 {
        src += &format!("function g{i}(xs: i64[]) {{\n  g{}(xs);\n}}\n", i - 1);
    }
    src += "function main() {\n  const xs: i64[] = [];\n  g1499(xs);\n}\n";
    let p = ok_src(&src);
    assert_eq!(func(&p, "g1499").params[0].mode, PassMode::BorrowMut);
}

/// `Math.max` / `Math.min` of up to 16 plain arguments compile to a balanced tree of `max2` /
/// `min2` calls, not to a chain as deep as the call is wide, and wider calls keep the ordinary
/// call with its rest array: a chain or tree per argument made later passes quadratic (5,000
/// arguments took numrep from 3 ms to 247 ms, 20,000 took 127 s to build in debug).
#[test]
fn wide_math_min_max_calls_stay_shallow() {
    let _serial = serial();
    use velt_sema::hir::{Callee, Def, Expr, ExprKind as E};
    fn depth(e: &Expr) -> usize {
        match &e.kind {
            E::Call { args, .. } => 1 + args.iter().map(depth).max().unwrap_or(0),
            _ => 0,
        }
    }
    let list = |n: usize| -> String {
        let args: Vec<String> = (0..n).map(|i| format!("{}", (i * 7919) % 10007)).collect();
        args.join(", ")
    };
    let src = format!(
        "function narrow(): number {{\n  return Math.max({});\n}}\n\
         function odd(): number {{\n  return Math.min({});\n}}\n\
         function wide(): number {{\n  return Math.max({});\n}}\n\
         function main() {{\n  console.log(narrow(), odd(), wide());\n}}\n",
        list(16),
        list(9),
        list(5000)
    );
    let p = ok_src(&src);
    let named = |c: &Callee| match c {
        Callee::Def(d, _) => match p.def(*d) {
            Def::Fn(f) => f.name.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    // `min2` / `max2`, whatever path the name carries.
    let helper = |c: &Callee| {
        let n = named(c);
        n.ends_with("min2") || n.ends_with("max2")
    };
    for (name, calls, deepest) in [("narrow", 15, 4), ("odd", 8, 4), ("wide", 0, 0)] {
        let f = func(&p, name);
        let helpers = common::hir_walk::calls(f)
            .into_iter()
            .filter(|(c, _)| helper(c))
            .count();
        let d = common::hir_walk::exprs(f)
            .into_iter()
            .filter(|e| matches!(&e.kind, E::Call { callee, .. } if helper(callee)))
            .map(depth)
            .max()
            .unwrap_or(0);
        assert_eq!(
            (helpers, d),
            (calls, deepest),
            "{name}: helper calls and their depth"
        );
    }
}

/// The check of stores by key (`ownership::local_async::keyed`) on `n` classes and `n` function
/// values, reached from a callback a dependency spawns. The shapes are those of
/// `bench/compile/keyed/gen.py`, which measures them by instructions: every class stores by the
/// one open key (`A`), by a constant key of its own (`B`), passing its parameter on as well, so
/// that the functions form one cycle through the hooks (`B2`), `n` function types with their own
/// values (`T`), those with a constant key per type and a value that is not new, next to `A`'s `n`
/// values of `(any, any)` (`TK`), `n` function types and `n` values of other types that an open
/// parameter would match (`TW`), or a
/// cycle of classes each calling the function it is given with a box of its own type (`L`).
fn keyed_program(shape: &str, n: usize, handler: &str) -> Loaded {
    let dir = std::env::temp_dir().join(format!("velt-keyed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("pool.velt"),
        "export async function onEachWorker(work: () => Promise<void>) {\n  await spawn(work());\n}\n",
    )
    .unwrap();
    let mut src = String::from("import { onEachWorker } from \"./pool\";\n");
    src += "class App {\n  plugins: string[] = [];\n}\nclass Holder {\n  app: App;\n  k7: string[] = [];\n  other: string[] = [];\n  constructor(a: App) {\n    this.app = a;\n  }\n}\n";
    if shape == "TW" {
        for i in 0..n {
            src += &format!(
                "class D{i} {{ out: any = null; }}\ntype W{i} = (a: any, d: D{i}) => void;\nconst w{i}: W{i}[] = [];\n\
                 const v{i}: (d: D{i}, v: any) => void = (d: D{i}, v: any): void => {{ const o: any = d; o[\"out\"] = v; }};\n"
            );
        }
        src += "function setup(o: any): void {\n";
        for i in 0..n {
            src += &format!(
                "  v{i}(new D{i}(), 1);\n  if (w{i}.length > 0) {{ w{i}[0](o, new D{i}()); }}\n"
            );
        }
    } else if shape == "T" {
        for i in 0..n {
            src += &format!(
                "class D{i} {{ out: any = null; cb: (d: D{i}, v: any) => void = (d: D{i}, v: any): void => \
                 {{ const o: any = d; o[\"out\"] = v; }}; run(v: any): void {{ this.cb(this, v); }} }}\n"
            );
        }
        src += "function setup(o: any): void {\n";
        for i in 0..n {
            src += &format!("  new D{i}().run(\"x\");\n");
        }
    } else {
        src += "type Hook = (o: any, v: any) => void;\nconst hooks: Hook[] = [];\n";
        for i in 0..n {
            let (m, line) = (i % 7, shape);
            let line = match line {
                "A" | "L" | "TK" => format!("p[key + \"\"] = v; hooks[{m}](this.peer, v);"),
                "B" => format!("p[\"k{i}\"] = v; hooks[{m}](this.peer, v);"),
                _ => format!("p[\"k{i}\"] = v; hooks[{m}](p, v);"),
            };
            src += &format!(
                "class C{i} {{ peer: any = null; put(p: any, key: string, v: any): void {{ {line} }} }}\n"
            );
        }
        if shape == "L" {
            src += "const lhooks: ((a: any, f: (o: any, x: any) => void) => void)[] = [];\n";
            for i in 0..n {
                let m = i % 7;
                src += &format!(
                    "class Box{i} {{ items: string[] = []; }}\nclass L{i} {{ box: Box{i} = new Box{i}(); \
                     put(p: any, f: (o: any, x: any) => void): void {{ f(p, this.box); lhooks[{m}](p, f); }} }}\n"
                );
            }
        }
        if shape == "TK" {
            src += "class Own {\n  list: string[] = [];\n}\n";
            for i in 0..n {
                src += &format!(
                    "class D{i} {{ out: any = null; k{i}: string[] = []; cb: (d: D{i}, v: any) => void = (d: D{i}, v: any): void => \
                     {{ const o: any = d; o[\"k{i}\"] = v; }}; run(v: any): void {{ this.cb(this, v); }} }}\nconst dconv{i}: any = new D{i}();\n"
                );
            }
        }
        src += "function setup(o: any): void {\n";
        if shape == "TK" {
            src += "  const own = new Own();\n";
            for i in 0..n {
                src += &format!("  new D{i}().run(own.list);\n");
            }
        }
        if shape == "L" {
            for i in 0..n {
                src += &format!(
                    "  lhooks.push((a: any, f: (o: any, x: any) => void): void => {{ new L{i}().put(a, f); }});\n"
                );
            }
            src += "  lhooks[0](o, (p: any, x: any): void => { p[\"out\"] = x; });\n";
        }
        for i in 0..n {
            src += &format!(
                "  const c{i}: any = new C{i}();\n  hooks.push((a: any, b: any): void => {{ new C{i}().put(a, \"out\", b); }});\n"
            );
        }
    }
    src += "}\n";
    src += &format!(
        "async function main() {{\n  const app = new App();\n  await onEachWorker(async (): Promise<void> => {{\n{handler}\n  }});\n}}\n"
    );
    let mut loaded = load_src_at(&dir.join("main.velt"), &src);
    for m in &mut loaded.modules {
        m.is_dependency |= m.path.ends_with("pool");
    }
    loaded
}

/// What the handlers of [`keyed_program`] do when the program must compile.
const KEYED_OK: &str =
    "    const own: any = { n: 1 };\n    setup(own);\n    console.log(app.plugins.length);";

/// The work of the check of stores by key grows with the program, not with its square: what a
/// constant key per class, a parameter passed on through the hooks or a function type per class
/// made quadratic (33%, 53% and 5% of a whole `velt check` at N = 800). Counted, not timed.
#[test]
fn stores_by_key_grow_linearly() {
    let keyed = || [check_work().keyed];
    let mut failed = vec![];
    for shape in ["A", "B", "B2", "T", "TK", "TW", "L"] {
        let load = |n| keyed_program(shape, n, KEYED_OK);
        // The check runs on these programs: no work at all would pass the comparison below.
        let _serial = serial();
        let work = counted_work(&load(100), &keyed)[0];
        drop(_serial);
        assert!(work >= 100, "{shape}: only {work} steps at N = 100");
        failed.extend(nonlinear_counted(
            &[100, 200, 400, 800],
            load,
            [shape],
            keyed,
            1.5,
        ));
    }
    assert!(
        failed.is_empty(),
        "{}",
        failed.join(
            "
"
        )
    );
}

/// However the keys are kept, a key still reaches the store it is for, and only that one: `k7` goes
/// from `C7.put` through the hooks (a cycle of all the classes) to the handler's call of a hook,
/// where it feeds the field of that name of a new object holding the capture; no store has the key
/// `other`.
#[test]
fn a_key_reaches_a_store_through_the_cycle_of_hooks() {
    let _serial = serial();
    let handler = |field: &str| {
        format!(
            "    const c = new Holder(app);\n    hooks[0](c, app.plugins);\n    c.{field}.push(\"x\");"
        )
    };
    let loaded = keyed_program("B2", 20, &handler("k7"));
    let (program, diags) = loaded.check();
    let text = loaded.render(&diags);
    assert!(program.is_none(), "{text}");
    assert!(text.contains("changes `c.k7`"), "{text}");
    assert!(text.contains("by key"), "{text}");
    let loaded = keyed_program("B2", 20, &handler("other"));
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
}
