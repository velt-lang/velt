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

/// Each callback that runs on other threads was walked with all it calls for what it changes.
#[test]
fn what_crossing_callbacks_call_is_walked_once() {
    let walks = || [check_work().change_walks];
    for changes in [false, true] {
        let load = |n| load_src(&crossing_into_one_graph(n, changes));
        assert_linear_counted(&[20, 80], load, ["walks"], walks, 1.5);
    }
}

/// `n` classes that refer to each other, and `n` closures put in `shared(...)`, each of which captures
/// an object of one of them and (`changes`) changes it.
fn crossing_objects(n: usize, changes: bool) -> String {
    let change = if changes { "x.n = k; " } else { "" };
    let classes: String = (0..n)
        .map(|i| {
            format!(
                "class C{i} {{ left: C{} | null = null; right: C{} | null = null; n = 0; }}\n\
                 function use{i}(x: C{i}, k: number): number {{ {change}const y = [x]; \
                 return y.length + (x.left ? x.left.n : 0) + k; }}\n",
                (2 * i + 1) % n,
                (2 * i + 2) % n
            )
        })
        .collect();
    let closures: String = (0..n)
        .map(|i| {
            format!(
                "  const s{i} = new C{i}();\n  const k{i} = shared((k: number) => use{i}(s{i}, k));\n  \
                 sum += k{i}(8);\n"
            )
        })
        .collect();
    format!("{classes}function main() {{\n  let sum = 0;\n{closures}  console.log(sum);\n}}\n")
}

/// What the values of a type may hold was found anew for each closure that changes something, and the
/// functions it calls walked again, though only the message is made of them: 10.7 s in a round of a
/// large library (#7066). Each closure has a type of its own here, whose set is every class.
#[test]
fn what_types_hold_is_found_once_for_all_closures() {
    let work = || [check_work().held_parts];
    let _serial = serial();
    let empty = counted_work(&load_src("function main() {}"), &work)[0];
    let of = |changes| counted_work(&load_src(&crossing_objects(40, changes)), &work)[0] - empty;
    let (asked, told) = (of(false), of(true));
    assert!(asked > 0, "no type is looked into");
    assert!(
        told <= asked + asked / 4,
        "{asked} types looked into for closures that change nothing, {told} for those that do"
    );
}
