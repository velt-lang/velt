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

/// A closure for each of `n` classes, which captures an object of it and hands what all of them hold
/// to 20 functions that call each other. `alone` more hold nothing but a list of names.
fn closures_over_classes(n: usize, alone: usize) -> String {
    let classes: String = (0..n)
        .map(|i| format!("class C{i} {{ hub: Hub | null = null; n = {i}; }}\n"))
        .collect();
    let fields: String = (0..n)
        .map(|i| format!(" c{i}: C{i} | null = null;"))
        .collect();
    let functions: String = (0..20)
        .map(|i| {
            format!(
                "function walk{i}(h: Hub | null, d: number): number {{\n  if (h === null || d > 9) return d;\n  \
                 return walk{}(h, d + 1) + h.names.length;\n}}\n",
                (i + 1) % 20
            )
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const c{i} = new C{i}();\n  list.push((k: number) => walk{}(c{i}.hub, k) + c{i}.n);\n",
                i % 20
            )
        })
        .collect();
    let lone: String = (0..alone)
        .map(|i| {
            format!(
                "  const a{i}: string[] = [\"a\"];\n  list.push((k: number) => size(a{i}) + k);\n"
            )
        })
        .collect();
    format!(
        "{classes}class Hub {{ names: string[] = [];{fields} }}\n{functions}\
         function size(a: string[]): number {{ return a.length; }}\nfunction main() {{\n  \
         const run = shared((x: number) => x + 1);\n  const list: ((k: number) => number)[] = [];\n\
         {closures}{lone}  let sum = run(1);\n  for (const k of list) sum += k(8);\n  \
         console.log(sum);\n}}\n"
    )
}

/// Each function was walked again for each type of a captured value, also where the types hold the
/// same.
#[test]
fn a_function_is_walked_once_for_types_that_hold_the_same() {
    let walks = || [check_work().change_walks];
    let _serial = serial();
    let work = |n| counted_work(&load_src(&closures_over_classes(n, 2)), &walks)[0];
    let (few, many) = (work(5), work(40));
    assert!(few >= 20, "the functions aren't walked: {few}");
    assert!(
        many < few + 20,
        "{few} functions walked for 5 classes, {many} for 40"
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
