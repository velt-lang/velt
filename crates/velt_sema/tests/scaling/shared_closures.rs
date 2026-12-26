//! What closures change of what they captured (#7066): asked of each closure of a program that puts a
//! function in `shared(...)`, and of each that runs on other threads. Each asked anew about all the
//! functions it reaches.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work, counted_work, serial};

/// `n` closures kept in a list that all call into the same `n` functions, which call each other,
/// in a program that puts a function in `shared(...)`.
fn closures_into_one_graph(n: usize) -> String {
    let functions: String = (0..n)
        .map(|i| {
            let next = |k: usize| match k < n {
                true => format!("walk{k}(s, d + 1)"),
                false => "d".to_string(),
            };
            format!(
                "function walk{i}(s: State, d: number): number {{\n  if (d > 9) return s.names.length;\n  \
                 return {} + {} + walk{}(s, d + 3);\n}}\n",
                next(2 * i + 1),
                next(2 * i + 2),
                i / 3
            )
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| format!("  list.push((k: number) => walk{}(s, k) + {i});\n", i % 5))
        .collect();
    format!(
        "interface State {{ names: string[]; seen: Map<string, number> }}\n{functions}\
         function main() {{\n  const s: State = {{ names: [\"a\"], seen: new Map() }};\n  \
         const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];\n\
         {closures}  let sum = run(1);\n  for (const k of list) sum += k(8);\n  console.log(sum);\n}}\n"
    )
}

/// Which closures change what they captured was found by a walk of all each of them reaches: 2.4 s
/// a round in a large application.
#[test]
fn what_closures_call_is_walked_once() {
    let walks = || [check_work().change_walks];
    let load = |n| load_src(&closures_into_one_graph(n));
    assert_linear_counted(&[20, 80], load, ["walks"], walks, 1.5);
    let _serial = serial();
    assert!(
        counted_work(&load(20), &walks)[0] >= 20,
        "no function is walked"
    );
}

/// `n` classes that each keep the same state, and `n` closures that each capture one of them and call
/// the same `n` functions with it, as the components of a user interface do.
fn closures_of_many_types(n: usize) -> String {
    let program = closures_into_one_graph(n);
    let (functions, _) = program.split_once("function main()").unwrap();
    let classes: String = (0..n)
        .map(|i| {
            format!("class C{i} {{ id = {i}; state: State; constructor(s: State) {{ this.state = s; }} }}\n")
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const c{i} = new C{i}(s);\n  list.push((k: number) => walk0(c{i}.state, k) + c{i}.id);\n"
            )
        })
        .collect();
    format!(
        "{functions}{classes}function main() {{\n  const s: State = {{ names: [\"a\"], seen: new Map() }};\n  \
         const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];\n\
         {closures}  let sum = run(1);\n  for (const k of list) sum += k(8);\n  console.log(sum);\n}}\n"
    )
}

/// Whether a function changes what it is given was asked anew for each type of value captured.
#[test]
fn what_closures_of_many_types_call_is_walked_once() {
    let walks = || [check_work().change_walks];
    let load = |n| load_src(&closures_of_many_types(n));
    assert_linear_counted(&[20, 80], load, ["walks"], walks, 1.5);
}

/// `n` functions that each call the next, and a closure into each.
fn closures_into_one_chain(n: usize) -> String {
    let functions: String = (0..n)
        .map(|i| {
            let next = match i + 1 < n {
                true => format!("step{}(s, d + 1)", i + 1),
                false => "d".to_string(),
            };
            format!("function step{i}(s: State, d: number): number {{\n  return s.names.length + {next};\n}}\n")
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| format!("  list.push((k: number) => step{i}(s, k));\n"))
        .collect();
    format!(
        "interface State {{ names: string[] }}\n{functions}function main() {{\n  \
         const s: State = {{ names: [\"a\"] }};\n  const run = shared((x: number) => x + 1);\n  \
         const list: ((k: number) => number)[] = [];\n{closures}  let sum = run(1);\n  \
         for (const k of list) sum += k(8);\n  console.log(sum);\n}}\n"
    )
}

/// A walk that ended 48 calls down kept nothing of what it found, so each closure into a chain
/// longer than that walked 48 functions.
#[test]
fn what_closures_into_a_long_chain_call_is_walked_once() {
    let walks = || [check_work().change_walks];
    let load = |n| load_src(&closures_into_one_chain(n));
    assert_linear_counted(&[40, 160], load, ["walks"], walks, 1.5);
}

/// [`closures_into_one_graph`] with each closure put in `shared(...)` itself, and (`changes`) changing
/// what it captured after the calls.
fn crossing_into_one_graph(n: usize, changes: bool) -> String {
    let program = closures_into_one_graph(n);
    let then = if changes { "touch" } else { "keep" };
    let (functions, _) = program.split_once("function main()").unwrap();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const s{i} = s.clone();\n  const k{i} = shared((k: number) => walk{}(s{i}, k) + {then}(s{i}) + {i});\n  \
                 sum += k{i}(8);\n",
                i % 5
            )
        })
        .collect();
    format!(
        "{functions}function keep(s: State): number {{ return s.names.length; }}\n\
         function touch(s: State): number {{ s.names.push(\"b\"); return 1; }}\nfunction main() {{\n  const s: State = {{ names: [\"a\"], seen: new Map() }};\n  \
         let sum = 0;\n{closures}  console.log(sum);\n}}\n"
    )
}

/// Each callback that runs on other threads was walked with all it calls for what it changes, and once
/// more for the message where it changes something: only what leads to the change is now.
#[test]
fn what_crossing_callbacks_call_is_walked_once() {
    let walks = || check_work().change_walks;
    let load = |n| load_src(&crossing_into_one_graph(n, false));
    assert_linear_counted(&[20, 80], load, ["walks"], || [walks()], 1.5);
    let _serial = serial();
    let [few, many] = [20, 80].map(|n| refused(&crossing_into_one_graph(n, true), n, walks));
    assert!(
        many <= 6 * few,
        "{few} functions walked for 20 closures that change something, {many} for 80"
    );
}

/// The work of a check that reports `errors` errors, by `counter`.
fn refused(src: &str, errors: usize, counter: impl Fn() -> u64) -> u64 {
    let l = load_src(src);
    let before = counter();
    let (_, d) = l.check();
    let work = counter() - before;
    let found = d.iter().filter(|d| d.is_error()).count();
    assert_eq!(found, errors, "errors:\n{}", l.render(&d));
    work
}

/// `classes` classes that refer to each other, and `n` closures put in `shared(...)`, each of which
/// changes an object of one of them it captured.
fn crossing_objects(classes: usize, n: usize) -> String {
    let made: String = (0..classes)
        .map(|i| {
            format!(
                "class C{i} {{ left: C{} | null = null; right: C{} | null = null; n = 0; }}\n",
                (2 * i + 1) % classes,
                (2 * i + 2) % classes
            )
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const s{i} = new C0();\n  const k{i} = shared((k: number) => use(s{i}, k));\n  \
                 sum += k{i}(8);\n"
            )
        })
        .collect();
    format!(
        "{made}function use(x: C0, k: number): number {{ const y = [x]; const z = y[0]; z.n = k; return y.length; }}\n\
         function main() {{\n  let sum = 0;\n{closures}  console.log(sum);\n}}\n"
    )
}

/// What the values of a type may hold was found anew for each closure that changes something, though
/// only the message is made of it: 10.7 s in a round of a large library (#7066).
#[test]
fn what_types_hold_is_found_once_for_all_closures() {
    let _serial = serial();
    let [few, many] =
        [5, 40].map(|n| refused(&crossing_objects(40, n), n, || check_work().held_parts));
    assert!(few > 0, "no type is looked into");
    assert!(
        many <= few + few / 4,
        "{few} types looked into for 5 closures, {many} for 40"
    );
}

/// `n` functions that each keep a closure which changes what it captured and calls all closures kept,
/// so that each may be called again while it runs.
fn closures_that_call_each_other(n: usize) -> String {
    let functions: String = (0..n)
        .map(|i| {
            format!(
                "function use{i}(): void {{\n  const seen: string[] = [];\n  hooks.push(() => {{\n    seen.push(\"x\");\n    \
                 if (seen.length < 2) {{ run(); }}\n  }});\n}}\nuse{i}();\n"
            )
        })
        .collect();
    format!(
        "const hooks: (() => void)[] = [];\nfunction run(): void {{ for (const h of hooks) {{ h(); }} }}\n\
         {functions}run();\nconsole.log(hooks.length);\n"
    )
}

/// What a closure may run again was walked anew for each closure, and each call of a function value
/// was tested against every one of the program.
#[test]
fn what_closures_run_again_is_found_once() {
    let reads = || [check_work().call_reads];
    let load = |n| load_src(&closures_that_call_each_other(n));
    assert_linear_counted(&[20, 80], load, ["bodies and values"], reads, 1.5);
}

/// `n` closures of one type that `main` keeps, in a program whose workers hold functions.
fn closures_beside_workers(n: usize) -> String {
    let made: String = (0..n)
        .map(|i| format!("function add{i}(s: string[]): void {{ hooks.push(() => {{ s.push(\"{i}\"); }}); }}\nadd{i}([]);\n"))
        .collect();
    let types: String = (0..8)
        .map(|i| format!("  f{i}: ((x: P{i}) => number) | null = null;\n"))
        .collect();
    let params: String = (0..8)
        .map(|i| format!("class P{i} {{ n = {i}; }}\n"))
        .collect();
    format!(
        "import {{ installOnWorkers }} from \"velt/task\";\n{params}class Tools {{\n  scale = 8;\n{types}}}\n\
         const hooks: (() => void)[] = [];\n{made}\
         const workers = installOnWorkers(new Tools());\n\
         const r = await workers.spawnOn(0, async (tools) => tools.scale * 2);\nconsole.log(r, hooks.length);\n"
    )
}

/// Each closure of the program was tested against every function type that workers hold.
#[test]
fn whether_workers_find_a_closure_is_asked_per_type() {
    let fits = || [check_work().worker_fits];
    let _serial = serial();
    let [few, many] =
        [20, 80].map(|n| counted_work(&load_src(&closures_beside_workers(n)), &fits)[0]);
    assert!(few > 0, "no closure is tested");
    assert!(
        many <= few + few / 4,
        "{few} tests for 20 closures, {many} for 80"
    );
}
