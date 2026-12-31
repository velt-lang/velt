//! Facts of the whole program live in tables of the program, not in the definitions they are
//! about (#2943): a std definition's checked form is the same whatever the program does with it.

mod common;

use common::programs::{err_src, ok_src};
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

/// A closure that changes what it captured, and ways out of the compiler's sight.
const MAKES: &str = "type F = (x: number) => number;\n\
     function mk(): F { let n = 0; return (x) => { n += x; return n; }; }\n\
     function other(): (a: string, b: string) => string {\n\
       let t = \"\"; return (a, b) => { t += a + b; return t; };\n\
     }\n\
     class Bx<T> { v: T; constructor(v: T) { this.v = v; } take(): T { return this.v; } }\n";

/// Are the closures of `mk` and of `other` among those that change what they captured?
fn changers(rest: &str) -> [bool; 2] {
    let p = ok_src(&format!("{MAKES}{rest}"));
    ["mk", "other"].map(|f| {
        let (d, _) = function(&p, &format!("{f}::{{closure#0}}"));
        p.changes_held.contains(&d)
    })
}

/// Of the closures that change what they captured, those are found that may get into `shared(...)`:
/// of a type it holds, or captured by one. A program that shares one function of a type of its own
/// asked it of every closure (#7066).
#[test]
fn only_closures_that_may_be_shared_are_asked_what_they_change() {
    let main = |share: &str| {
        format!(
            "function main() {{\n  const fs = [mk()];\n  const s = {share};\n  \
             console.log(s == null, fs.length, other()(\"a\", \"b\"));\n}}"
        )
    };
    assert_eq!(
        changers(&main("shared((x: boolean) => !x)")),
        [false, false]
    );
    assert_eq!(changers(&main("shared(fs.pop()!)")), [true, false]);
}

/// However it gets there.
#[test]
fn a_closure_shared_by_a_detour_is_asked_what_it_changes() {
    for (way, program) in [
        ("an array", "function main() { const fs = [mk()]; console.log(shared(fs.pop()!)(1)); }"),
        (
            "a map",
            "function main() { const m = new Map<string, F>(); m.set(\"a\", mk());\n  \
             console.log(shared(m.get(\"a\")!)(1)); }",
        ),
        (
            "a generic class",
            "function main() { console.log(shared(new Bx<F>(mk()).take())(1)); }",
        ),
        (
            "a generic function that shares",
            "function share<T>(v: T): shared<T> { return shared(v); }\n\
             function main() { const fs = [mk()]; console.log(share<F>(fs.pop()!)(1)); }",
        ),
        (
            "a field",
            "class Has { f: F; constructor(f: F) { this.f = f; } }\n\
             function main() { const h = [new Has(mk())]; console.log(shared((x: number) => h[0].f(x))(1)); }",
        ),
        (
            "an object in it",
            "function main() { const fs = [mk()]; const s = shared({ id: 1, f: fs.pop()! }); console.log(s == null); }",
        ),
        (
            "a closure that is given back",
            "function calls(f: F): (s: string) => number { return (s) => f(s.length); }\n\
             function main() { const fs = [calls(mk())]; console.log(shared(fs.pop()!)(\"a\")); }",
        ),
        (
            "an interface",
            "interface Runs { run(x: number): number }\n\
             class Runner implements Runs { f: F; constructor(f: F) { this.f = f; } run(x: number): number { return this.f(x); } }\n\
             function main() { const rs: Runs[] = [new Runner(mk())]; console.log(shared((s: string) => rs[0].run(1))(\"a\")); }",
        ),
        (
            "a subclass",
            "class Base { id = 1; }\n\
             class Sub extends Base { f: F; constructor(f: F) { super(); this.f = f; } }\n\
             function main() { const bs: Base[] = [new Sub(mk())]; console.log(shared((s: string) => bs[0].id)(\"a\")); }",
        ),
        (
            "a type with more parameters",
            "type G = (x: number, y: string) => number;\n\
             function main() { const gs: G[] = [mk()]; console.log(shared(gs.pop()!)(1, \"a\")); }",
        ),
        (
            "a spawned task",
            "async function work(f: shared<F>): Promise<number> { return f(1); }\n\
             async function main() { const fs = [mk()]; const s = shared(fs.pop()!); console.log(await spawn(work(s.clone()))); }",
        ),
        (
            "a module constant",
            "const all = [mk()];\nconst s = shared(all[0]);\nfunction main() { console.log(s(1)); }",
        ),
    ] {
        assert!(changers(program)[0], "by {way}");
    }
    // By way of an `any` it is refused.
    let any = "function main() { const all: any[] = [mk()]; console.log(shared(all[0] as F)(1)); }";
    let said = err_src(&format!("{MAKES}{any}"));
    assert!(
        said.contains("must stay on the task that created it"),
        "{said}"
    );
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

/// What a program's own code does is found by one walk, a bit for each question. That it passes
/// another object as `this` once shared the bit of its throwing `toJSON`, so either was taken for
/// both.
#[test]
fn a_receiver_and_a_throwing_to_json_are_two_facts() {
    let with = |more: &str| {
        let p = ok_src(&format!(
            "function text(v: any): string {{ return JSON.stringify(v); }}
             function make() {{ return {{ n: 1, m() {{ return this.n; }} }}; }}
             function main() {{ console.log(text(1), make().m()); {more} }}"
        ));
        let throws = match &p.defs[function(&p, "text").0 .0 as usize] {
            Def::Fn(f) => f.throws.is_some(),
            _ => unreachable!(),
        };
        (throws, format!("{:?}", p.defs).contains("#call m"))
    };
    assert_eq!(with(""), (false, false));
    let receiver = "const o: any = { a: 1 }; console.log(Reflect.get(o, \"a\", { a: 2 }));";
    assert_eq!(with(receiver), (false, true));
    let to_json =
        "const o: any = { toJSON() { throw new Error(\"no\"); } }; try { text(o); } catch (e) {}";
    assert_eq!(with(to_json), (true, false));
}

/// Reading a value's class makes the classes' objects, for which the checker tries what a static field
/// takes: no `undefined` that the program puts where a type has no place for one, which would make every
/// class one that may be a proxy.
#[test]
fn a_classs_static_field_is_no_nothing_in_a_slot() {
    let with = |more: &str| {
        ok_src(&format!(
            "class Counter {{ static made = 0; n = 1; }}
             function main() {{
               const proxy: any = new Proxy({{}}, {{}});
               const value: any = new Counter();
               console.log(value.constructor === Counter, proxy.n);
               {more}
             }}"
        ))
    };
    assert!(!with("").nothing_slots);
    assert!(with("const none = null! as Counter; console.log(none === value);").nothing_slots);
}
