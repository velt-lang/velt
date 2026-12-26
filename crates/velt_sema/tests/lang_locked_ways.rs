//! The ways the code of a lock's callback comes to use module state (`module_state_reach`): each
//! program has one lock and one way, so a way that isn't followed is a program accepted that may
//! wait for ever. The check looks only at what the callbacks reach before it decides that none
//! uses module state, so every way must count there too, not only in the diagnostic's walk.

mod common;

use common::programs::load_src;
use velt_sema::{check_with, CheckOptions};

/// What the program has besides `count` and the lock `m`, and the body of the lock's callback.
const WAYS: &[(&str, &str, &str)] = &[
    ("a use of its own", "", "count += v;"),
    ("a function", "function bump(): void { count++; }", "bump();"),
    (
        "a function that calls one",
        "function bump(): void { count++; }\nfunction twice(): void { bump(); bump(); }",
        "twice();",
    ),
    (
        "a callback kept in a field",
        "class Job { constructor(public run: () => void) {} }\nconst job = () => new Job(() => { count++; });",
        "job().run();",
    ),
    (
        "a callback given through a generic",
        "function call<T>(f: () => T): T { return f(); }\nfunction next(): number { return ++count; }",
        "v += call(next);",
    ),
    (
        "a callback of an array's method",
        "function add(x: number): number { return x + ++count; }",
        "v += [1, 2].map(add).length;",
    ),
    (
        "a method an interface has",
        "interface Step { go(): void }\nclass Counts implements Step { go(): void { count++; } }\nfunction run(s: Step): void { s.go(); }",
        "run(new Counts());",
    ),
    (
        "a method a subclass overrides",
        "class Quiet { go(): void {} }\nclass Counts extends Quiet { override go(): void { count++; } }\nfunction made(loud: boolean): Quiet { return loud ? new Counts() : new Quiet(); }",
        "made(v > 0).go();",
    ),
    (
        "an accessor",
        "class Counts { get next(): number { return ++count; } }",
        "v += new Counts().next;",
    ),
    (
        "a constructor",
        "class Counts { id: number; constructor() { this.id = ++count; } }",
        "v += new Counts().id;",
    ),
    (
        "the text of an object",
        "class Named { toString(): string { return \"n\" + ++count; } }",
        "v += `${new Named()}`.length;",
    ),
    (
        "the JSON of an object",
        "class Saved { toJSON(): number { return ++count; } }",
        "v += JSON.stringify({ a: new Saved() }).length;",
    ),
    (
        "the end of a `using`",
        "class Held { [Symbol.dispose](): void { count++; } }",
        "using h = new Held();\n    v += 1;",
    ),
    (
        "the end of a value in an array",
        "class Held { id = 1; [Symbol.dispose](): void { count++; } }\nfunction held(): Held[] { return [new Held()]; }",
        "v += held().length;",
    ),
    (
        "the text of a type parameter's value",
        "class Named { toString(): string { return \"n\" + ++count; } }\nfunction text<T>(x: T): string { return `${x}`; }",
        "v += text(new Named()).length;",
    ),
    (
        "a generator given to a function",
        "function* ticks(): Generator<number> { yield ++count; }\nconst made = (): Generator<number> => ticks();\nfunction first(g: Generator<number>): number { return g.next().value ?? 0; }\nclass Kept { constructor(public g: Generator<number>) {} }\nfunction kept(): Kept { return new Kept(made()); }",
        "v += first(kept().g);",
    ),
    (
        "a generator",
        "function* ticks(): Generator<number> { yield ++count; }",
        "for (const x of ticks()) v += x;",
    ),
    (
        "an iterator of the program's",
        "class Ticks implements Iterable<number> { [Symbol.iterator](): Iterator<number> { count++; return [1][Symbol.iterator](); } }",
        "for (const x of new Ticks()) v += x;",
    ),
];

/// The errors of the program with `decls` whose lock's callback does `body`.
fn state_errors(decls: &str, body: &str) -> Vec<String> {
    let src = format!(
        "let count = 0;\n{decls}\nfunction main() {{\n  const m = new Mutex<number>(0);\n  m.with((v) => {{\n    {body}\n  }});\n  console.log(count);\n}}\nmain();\n"
    );
    errors(&src)
}

/// The errors of `src`, none when it is accepted: of a build, and of a check alone, which follows
/// the callbacks also in a program with `any`. The same of both.
fn errors(src: &str) -> Vec<String> {
    let load = load_src(src);
    let [build, check] = [false, true].map(|check_only| {
        let opts = CheckOptions {
            check_only,
            ..CheckOptions::default()
        };
        let (_, found) = check_with(&load.modules, load.root, opts);
        (load.render(&found).lines())
            .filter(|l| l.contains("error"))
            .map(|l| l.trim().to_string())
            .collect::<Vec<_>>()
    });
    match build == check {
        true => build,
        false => vec![format!("build: {build:?}, check: {check:?}")],
    }
}

#[test]
fn each_way_to_module_state_refuses_a_lock_s_callback() {
    let mut missed = vec![];
    for (way, decls, body) in WAYS {
        let got = state_errors(decls, body);
        let refused = "the function passed to `with` may use module state";
        if !matches!(&got[..], [one] if one.contains(refused)) {
            missed.push(format!("{way}: {got:#?}"));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

/// The callback itself a named function, and one whose body nothing tells.
#[test]
fn a_callback_that_is_no_closure_is_refused_too() {
    let named = "let count = 0;\nfunction bump(v: number): void { count += v; }\nfunction main() {\n  const m = new Mutex<number>(0);\n  m.with(bump);\n  console.log(count);\n}\nmain();\n";
    let given = "let count = 0;\nfunction locked(m: Mutex<number>, f: (v: number) => void): void {\n  m.with(f);\n}\nfunction main() {\n  locked(new Mutex<number>(0), (v) => { count += v; });\n  console.log(count);\n}\nmain();\n";
    for src in [named, given] {
        let got = errors(src);
        assert!(
            matches!(&got[..], [one] if one.contains("may use module state")),
            "{got:#?}"
        );
    }
}

/// A generator made outside the callback, which only resumes it.
#[test]
fn a_generator_from_outside_refuses_the_callback_that_resumes_it() {
    let got = errors(
        r#"let count = 0;
function* ticks(): Generator<number> { yield ++count; }
function main() {
  const m = new Mutex<number>(0);
  const g = ticks();
  m.with((v) => { v += g.next().value ?? 0; });
  console.log(count);
}
main();
"#,
    );
    assert!(
        matches!(&got[..], [one] if one.contains("may use module state")),
        "{got:#?}"
    );
}
