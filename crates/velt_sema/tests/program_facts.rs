//! Facts of the whole program live in tables of the program, not in the definitions they are
//! about (#2943): a std definition's checked form is the same whatever the program does with it.

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Def, DefId, Program};

/// The std object type named `name` and its checked definition, as text.
fn class(p: &Program, name: &str) -> (DefId, String) {
    let (i, d) = (p.defs.iter().enumerate())
        .find(|(_, d)| matches!(d, Def::Adt(a) if a.name == name))
        .unwrap_or_else(|| panic!("no class {name}"));
    (DefId(i as u32), format!("{d:?}"))
}

#[test]
fn assigning_a_std_types_field_changes_the_program_not_the_type() {
    // std never assigns a `QueuingStrategy`'s field; this program does.
    let reads = ok_src(
        "import { QueuingStrategy } from \"velt/io\";
         function main() { const q: QueuingStrategy = { highWaterMark: 1 }; console.log(q.highWaterMark); }",
    );
    let writes = ok_src(
        "import { QueuingStrategy } from \"velt/io\";
         function main() { const q: QueuingStrategy = { highWaterMark: 1 }; q.highWaterMark = 2; console.log(q.highWaterMark); }",
    );
    let name = "std/io/streams/types::QueuingStrategy";
    let (d1, read_form) = class(&reads, name);
    let (d2, written_form) = class(&writes, name);
    assert_eq!(read_form, written_form);
    assert!(writes.assigned_objects.contains(&d2));
    assert!(!reads.assigned_objects.contains(&d1));
}

/// The function named `name` and its checked definition, as text.
fn function(p: &Program, name: &str) -> (DefId, String) {
    let (i, d) = (p.defs.iter().enumerate())
        .find(|(_, d)| matches!(d, Def::Fn(f) if f.name == name))
        .unwrap_or_else(|| panic!("no function {name}"));
    (DefId(i as u32), format!("{d:?}"))
}

#[test]
fn putting_a_function_in_shared_changes_the_program_not_the_closures() {
    // `make`'s closure changes what it captured; only the second program puts a function in
    // `shared(...)`, which makes the program find such closures (`Program::changes_held`).
    let make = "function make(): () => void { let n: i64 = 0; return () => { n += 1; }; }";
    let plain = ok_src(&format!("{make}\nasync function main() {{ make()(); }}"));
    let sharing = ok_src(&format!(
        "{make}\nasync function main() {{ make()(); const s = shared(() => {{}}); console.log(s == null); }}"
    ));
    let name = "make::{closure#0}";
    let (d1, plain_form) = function(&plain, name);
    let (d2, sharing_form) = function(&sharing, name);
    assert_eq!(plain_form, sharing_form);
    assert!(sharing.changes_held.contains(&d2));
    assert!(!plain.changes_held.contains(&d1));
}

/// Which closures change what they captured is kept from one to the next. `near` calls the function
/// that changes it, in a closure within a closure; `deep`, asked first, reaches it through so many
/// others that the walk ends on the way: that it found no change says nothing about `near`.
#[test]
fn a_walk_that_ended_too_deep_says_nothing_about_other_closures() {
    for calls in 44..=50 {
        let between: String = (1..calls)
            .map(|i| format!("function f{i}(s: State): void {{ f{}(s); }}\n", i + 1))
            .collect();
        let p = ok_src(&format!(
            "interface State {{ n: number }}\nconst rows = [[1], [2]];\n{between}\
             function f{calls}(s: State): void {{\n  \
             rows.forEach((row) => {{ row.forEach((y) => {{ s.n += y; }}); }});\n}}\n\
             function make(s: State): (() => void)[] {{\n  \
             return [() => f1(s), () => f{calls}(s)];\n}}\n\
             function main() {{\n  const s = shared(() => {{}});\n  \
             for (const f of make({{ n: 0 }})) f();\n  console.log(s == null);\n}}"
        ));
        let (near, _) = function(&p, "make::{closure#1}");
        assert!(p.changes_held.contains(&near), "{calls} calls");
    }
}

/// Whether a function changes what it is given of a captured value is asked once for all captured
/// values whose types give the same answers (`ownership::local_async::held_types::alike`). For those
/// that don't, the answer is each one's own, whichever is asked first: `made` returns two closures,
/// of which only the one named "changes" does.
#[test]
fn captured_types_that_hold_other_things_get_answers_of_their_own() {
    // `count` changes what a new object holds. That can be the captured value's only where that one
    // can hold an `Other`.
    let count = "class Hub { names: string[] = []; }
         class Other { n = 0; }
         class Pair { other: Other | null = null; constructor(public hub: Hub) {} }
         function give(p: Pair, o: Other): void { p.other = o; }
         function count(h: Hub): void { const p = new Pair(h); if (p.other !== null) p.other.n++; }
         class Plain { hub = new Hub(); size = 1; }";
    let uses = "give(new Pair(new Hub()), new Other());";
    let hold = "class Holds { hub = new Hub(); other = new Other(); }";
    let open = "class Open { hub = new Hub(); other: unknown = null; }";
    // A function that was captured is no object `set` could write: `x` is a new value to it.
    let set = "class Obj { n = 0; get: ((x: unknown) => unknown) | null = null; }
         function set(x: unknown): void { if (x instanceof Obj) x.n++; }";
    let cases = [
        (
            (format!("{count}\n{hold}"), uses),
            ("Holds", "Plain"),
            ["() => count(a.hub)", "() => count(b.hub)"],
        ),
        (
            (format!("{count}\n{open}"), uses),
            ("Open", "Plain"),
            ["() => count(a.hub)", "() => count(b.hub)"],
        ),
        (
            (set.to_string(), ""),
            ("Obj", "(x: unknown) => unknown"),
            ["() => set(a)", "() => set(b)"],
        ),
    ];
    for ((types, uses), (changed, kept), [changes, keeps]) in cases {
        for (first, second, at) in [(changes, keeps, 0), (keeps, changes, 1)] {
            let p = ok_src(&format!(
                "{types}\nfunction made(a: {changed}, b: {kept}): (() => unknown)[] {{\n  \
                 return [{first}, {second}];\n}}\n\
                 function main() {{\n  {uses}\n  const s = shared(() => {{}});\n  \
                 console.log(s == null, made.length);\n}}"
            ));
            for i in 0..2 {
                let (c, _) = function(&p, &format!("made::{{closure#{i}}}"));
                assert_eq!(
                    p.changes_held.contains(&c),
                    i == at,
                    "{changed} and {kept}: closure {i} of [{first}, {second}]"
                );
            }
        }
    }
}

#[test]
fn a_std_body_with_a_dispatch_over_the_programs_classes_is_the_programs_glue() {
    // `String(x)` of an `any`: sema writes a dispatch over the program's classes (here `C`'s
    // `toString`) into std's `anyString`, whose body is then this program's only.
    let p = ok_src(
        "class C { toString(): string { return \"c\"; } }
         function main() { const x: any = new C(); console.log(String(x)); }",
    );
    let (d, _) = function(&p, "std/lang/hooks/any_text::anyString");
    assert!(p.glue_bodies.contains(&d), "{:?}", p.glue_bodies);
    // Only library bodies are glue: `main` is the program's own.
    let (main, _) = function(&p, "main");
    assert!(!p.glue_bodies.contains(&main));
}
