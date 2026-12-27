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

/// [`closures_into_one_chain`] of `functions`, with the closures into those numbered `from` alone.
fn closures_into_a_deep_chain(functions: usize, from: &[usize]) -> String {
    let program = closures_into_one_chain(functions);
    let kept = |l: &&str| match l.trim().strip_prefix("list.push((k: number) => step") {
        Some(l) => from.contains(&l.split('(').next().unwrap().parse().unwrap()),
        None => true,
    };
    program.lines().filter(kept).collect::<Vec<_>>().join("\n")
}

/// More calls than fit the stack of a check, one in another.
const DEEP: usize = 16_000;

/// A chain of calls longer than the stack: the walk that reaches its end keeps nothing of the way
/// there, so those after it don't go down that far again.
#[test]
fn a_chain_longer_than_the_stack_is_walked_down_once() {
    let closures = |n| (0..n).collect::<Vec<_>>();
    let load = |n| load_src(&closures_into_a_deep_chain(DEEP, &closures(n)));
    let _serial = serial();
    let [few, many] = [10, 40].map(|n| counted_work(&load(n), &|| [check_work().change_walks])[0]);
    assert!(
        many - few <= 30 * 60,
        "{few} functions walked for 10 closures, {many} for 40"
    );
}

/// What such a walk left out is not taken for unchanged. A function on the way down changes something
/// after the call that leads on, in one it calls, where the walk back up doesn't look: a closure into
/// that function finds it.
#[test]
fn what_a_walk_the_stack_ended_left_out_is_found_from_nearby() {
    const CHANGES: usize = 5_000;
    let held = |from: &[usize]| {
        let next = format!("step{}(s, d + 1);", CHANGES + 1);
        let program = closures_into_a_deep_chain(DEEP, from).replace(
            &format!("return s.names.length + {next}"),
            &format!("const r = s.names.length + {next}\n  touch(s);\n  return r;"),
        );
        assert!(program.contains("touch(s)"));
        let log = "class Log { lines: string[] = []; }\nconst logs: Log[] = [new Log()];\n\
                   function logOf(s: State): Log { return logs[s.names.length]; }\n\
                   function touch(s: State): void { logOf(s).lines.push(\"x\"); }\n";
        let l = load_src(&format!("{log}{program}"));
        let (program, diags) = l.check();
        let program = program.unwrap_or_else(|| panic!("{}", l.render(&diags)));
        program.changes_held.len()
    };
    let _serial = serial();
    assert_eq!([held(&[0, 1]), held(&[0, 1, CHANGES])], [0, 1]);
}

/// `n` functions that each call the next, every seventh of which changes a log it looks up by the state
/// it is given, and `n` closures into them, over eight classes that hold that state and no log.
fn closures_over_a_changing_core(n: usize) -> String {
    let functions: String = (0..n)
        .map(|i| {
            let next = match i + 1 < n {
                true => format!("step{}(s, d + 1)", i + 1),
                false => "d".to_string(),
            };
            let change = if i % 7 == 6 { "logOf(s).lines.push(\"x\"); " } else { "" };
            format!(
                "function step{i}(s: State, d: number): number {{\n  const r = s.names.length + {next};\n  \
                 {change}return r;\n}}\n"
            )
        })
        .collect();
    let classes: String = (0..8)
        .map(|i| {
            format!("class C{i} {{ id = {i}; state: State; constructor(s: State) {{ this.state = s; }} }}\n")
        })
        .collect();
    let made: String = (0..8)
        .map(|i| format!("  const c{i} = new C{i}(s);\n"))
        .collect();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  list.push((k: number) => step{i}(c{0}.state, k) + c{0}.id);\n",
                i % 8
            )
        })
        .collect();
    format!(
        "class Log {{ lines: string[] = []; }}\nclass State {{ names: string[] = [\"a\"]; id = 0; }}\n\
         const logs: Log[] = [new Log()];\nfunction logOf(s: State): Log {{ return logs[s.id]; }}\n\
         {functions}{classes}function main() {{\n  const s = new State();\n  \
         const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];\n\
         {made}{closures}  let sum = run(1);\n  for (const k of list) sum += k(8);\n  console.log(sum);\n}}\n"
    )
}

/// Where the core of a program does change things, no type is asked for nothing: each function is walked
/// about once for all eight classes, which reply alike.
#[test]
fn a_core_that_changes_things_is_walked_once() {
    let walks = || [check_work().change_walks, check_work().reply_words];
    let load = |n| load_src(&closures_over_a_changing_core(n));
    assert_linear_counted(&[40, 160], load, ["walks", "replies"], walks, 1.5);
    let _serial = serial();
    let [walked, _] = counted_work(&load(160), &walks);
    assert!(
        (100..=200).contains(&walked),
        "{walked} walks of 160 functions"
    );
}

/// `n` classes that each hold an object of a class of their own, `n` closures that each capture one, and
/// one function that makes, by a number, an object of its own that holds one of those classes' too, and
/// changes that: whether the captured value may be what is changed is asked of each class, which each
/// reply differently.
fn closures_whose_types_differ(n: usize) -> String {
    let classes: String = (0..n)
        .map(|i| {
            format!(
                "class P{i} {{ n = {i}; }}\nclass C{i} {{ s = new State(); p = new P{i}(); }}\n\
                 class H{i} {{ s: State; p = new P{i}(); constructor(s: State) {{ this.s = s; }} }}\n"
            )
        })
        .collect();
    let changes: String = (0..n)
        .map(|i| format!("  if (k === {i}) {{ const h = new H{i}(s); h.p.n = k; }}\n"))
        .collect();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const c{i} = new C{i}();\n  list.push((k: number) => touch(c{i}.s, k) + c{i}.p.n);\n"
            )
        })
        .collect();
    format!(
        "class State {{ id = 0; }}\n{classes}function touch(s: State, k: number): number {{\n{changes}  return k;\n}}\n\
         function main() {{\n  const run = shared((x: number) => x + 1);\n  \
         const list: ((k: number) => number)[] = [];\n{closures}  let sum = run(1);\n  \
         for (const k of list) sum += k(8);\n  console.log(sum);\n}}\n"
    )
}

/// Types that all reply differently share nothing: each has its walk, and is compared with a few only.
#[test]
fn types_that_differ_are_compared_with_a_few() {
    let _serial = serial();
    let work = || [check_work().change_walks, check_work().reply_words];
    let [few, many] =
        [40, 160].map(|n| counted_work(&load_src(&closures_whose_types_differ(n)), &work));
    assert!(few[0] >= 40, "{few:?}: the types reply alike");
    assert!(
        many[0] <= 5 * few[0],
        "walks: {few:?} for 40, {many:?} for 160"
    );
    assert!(
        many[1] <= 17 * 4 * few[1].max(1),
        "replies: {few:?} for 40, {many:?} for 160"
    );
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

/// `n` closures that each hand an object of a ring of classes to a function, in a program that asks
/// of every closure whether it changes what it captured (one is in `shared`).
fn closures_over_a_ring(n: usize) -> String {
    let mut out = String::new();
    for i in 0..12 {
        let (a, b) = ((i + 1) % 12, i * 7 % 12);
        out += &format!("class C{i} {{ n: C{a} | null = null; m: C{b}[] = []; v = {i}; }}\n");
    }
    out += "function read(c: C0, k: number): number { const d = c.n; return d === null ? k : d.v + c.v; }\n";
    out += "function main() {\n  const c = new C0();\n  const run = shared((x: number) => x + 1);\n  let sum = run(1);\n  const fs: ((k: number) => number)[] = [];\n";
    for i in 0..n {
        out += &format!("  fs.push((k: number) => read(c, k) + {i});\n");
    }
    out + "  for (const f of fs) { sum += f(1); }\n  console.log(sum);\n}\nmain();\n"
}

/// Whether a value is shared by all who hold it is a fact of its type: it is found once, not for
/// each expression of each closure.
#[test]
fn a_closure_searches_no_type_again() {
    let _serial = serial();
    let work = |n: usize| {
        let start = check_work().type_search;
        let loaded = load_src(&closures_over_a_ring(n));
        let (program, diags) = loaded.check();
        assert!(program.is_some(), "{}", loaded.render(&diags));
        check_work().type_search - start
    };
    let (small, large) = (work(20), work(60));
    let each = (large - small) / 40;
    eprintln!("type_search: {small} with 20 closures, {large} with 60: {each} each");
    assert!(each < 12, "{each} types searched for each closure");
}
