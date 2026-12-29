//! One ordinary type error costs no other check of the program. The check of a program with errors
//! may run again, for errors that come from what it assumed (`velt_sema`'s `rounds`); an error that
//! is the same in every round is reported from the first (`velt_sema`'s `settled_errors`, #6905).

mod no_window;

use std::path::Path;

/// The rounds `velt check` of `file` in `dir` makes, one line for each kind with how many there
/// were, and what it reports.
fn check(dir: &Path, file: &str) -> (Vec<String>, String) {
    let home = tempfile::tempdir().unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", file])
        .current_dir(dir)
        .env("VELT_HOME", home.path())
        .env("VELT_SEMA_TIMINGS", "1")
        .env_remove("VELT_NO_SITE_VARS")
        .env_remove("VELT_SITE_VARS_FIRST")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let (timings, reports): (Vec<&str>, Vec<&str>) =
        err.lines().partition(|l| l.starts_with("velt-sema:"));
    // `velt-sema:   round: first   1.2 ms  x1`: the totals, longest first.
    let mut rounds: Vec<String> = (timings.iter())
        .filter_map(|l| l.strip_prefix("velt-sema:   round: "))
        .filter_map(|l| {
            let (name, times) = l.rsplit_once(" x")?;
            Some(format!("{} x{times}", name.split("  ").next()?))
        })
        .collect();
    rounds.sort();
    (rounds, reports.join("\n"))
}

/// A module with what the rounds look at: functions that throw, function types that say nothing of
/// it, callbacks, calls through `any` and numbers of more than one kind.
const LIB: &str = r#"
export class Signal<T> {
  #v: T;
  #subs: ((v: T) => void)[] = [];
  constructor(v: T) {
    this.#v = v;
  }
  get value(): T {
    return this.#v;
  }
  set value(v: T) {
    this.#v = v;
    for (const s of this.#subs) s(v);
  }
  on(f: (v: T) => void): void {
    this.#subs.push(f);
  }
}

export function signal<T>(v: T): Signal<T> {
  return new Signal(v);
}

export function parse(s: string): number {
  if (s === "") throw new RangeError("empty");
  return Number(s);
}

const readers: ((s: string) => number)[] = [parse, (s) => s.length];

export function read(s: string): number[] {
  const loose: any = parse;
  return [...readers.map((r) => r(s)), loose(s)];
}

const words = (label: string): string => label.split(" ").slice(1, 3).join(" ");

export const shown = (all: string[]): string[] => all.map(words);

export const half = new Float32Array([0.5])[0] * 3;
"#;

/// Each program has the one error it names, and is checked as often as without it.
#[test]
fn an_ordinary_error_starts_no_round() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.velt"), LIB).unwrap();
    let uses = "import { half, read, shown, signal } from \"./lib\";\n\
                try { console.log(read(\"\"), shown([\"a b c\"]), half); } catch (e) { console.log(String(e)); }\n\
                const label = signal(\"a\");\n";
    let with = |line: &str| {
        std::fs::write(dir.path().join("main.velt"), format!("{uses}{line}\n")).unwrap();
        check(dir.path(), "main.velt")
    };
    let (clean, reports) = with("console.log(label.value);");
    assert!(!reports.contains("error: "), "{reports}");
    assert!(!clean.is_empty(), "no rounds in the timings");
    for (line, says) in [
        ("const n: number = \"text\";", "expected f64, found string"),
        ("const n: i64 = label.value;", "expected i64, found string"),
        (
            "const s: string = read(\"1\");",
            "expected string, found f64[]",
        ),
        (
            "const b: boolean = label;",
            "expected boolean, found Signal<string>",
        ),
        (
            "console.log(label.valeu);",
            "no field `valeu` on type `Signal<string>`",
        ),
        (
            "label.off(() => {});",
            "no method named `off` found for type `Signal<string>`",
        ),
        ("console.log(lable);", "cannot find `lable` in this scope"),
    ] {
        let (rounds, reports) = with(line);
        assert!(reports.contains(says), "{line}: {reports}");
        assert_eq!(reports.matches("error: ").count(), 1, "{line}: {reports}");
        assert_eq!(rounds, clean, "{line} is checked again:\n{reports}");
    }
}

/// A valid program whose first round has an error of these kinds: a guard held by a constant
/// narrows what it is given only in the round after an error that asks for it. Reported at once,
/// the program would be refused; with an ordinary error beside it, only that one is told.
#[test]
fn an_error_that_a_guard_takes_away_is_not_reported() {
    let program = r#"
class Animal {
  constructor(public name: string) {}
}
class Dog extends Animal {
  bark(): string {
    return this.name + "!";
  }
  age = 3;
}
const isDog = (a: Animal): a is Dog => a instanceof Dog;
const all: Animal[] = [new Animal("a"), new Dog("d")];
console.log(all.filter(isDog)[0]!.bark());
for (const a of all) {
  if (isDog(a)) {
    console.log(a.age, a.bark());
  }
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let with = |line: &str| {
        std::fs::write(dir.path().join("main.velt"), format!("{program}{line}\n")).unwrap();
        check(dir.path(), "main.velt").1
    };
    let reports = with("");
    assert!(!reports.contains("error: "), "{reports}");
    let reports = with("const n: number = \"text\";");
    assert!(reports.contains("expected f64, found string"), "{reports}");
    assert_eq!(reports.matches("error: ").count(), 1, "{reports}");
}

/// A program with what the later rounds look at: a view of a union made from an `any`, a tuple
/// `as const` and objects with tags. Its functions, variables and types are written ones.
const WRITTEN: &str = r#"
interface Idle {
  readonly state: "idle";
  readonly value: number | undefined;
  go(): number;
}
interface Ready {
  readonly state: "ready";
  readonly value: number;
  go(): number;
}
let n = 0;
const wide = {
  get state(): string {
    return n > 0 ? "ready" : "idle";
  },
  get value(): number | undefined {
    return n > 0 ? n : undefined;
  },
  go(): number {
    n += 1;
    return n;
  },
};
const held: any = wide;
const state: Idle | Ready = held as Idle | Ready;
state.go();
if (state.state === "ready") console.log(state.value + 1);
const pair = ["a", 1] as const;
const kinds = [{ kind: "on", a: 1 }, { kind: "off", b: 2 }];
console.log(pair[0], kinds.length);

interface Opts {
  name: string;
  size?: number;
  mode: "a" | "b";
}
const pick = (o: Opts): string => o.name;
function show(o: Opts): string {
  return o.name;
}
function maybe(n: number): string | undefined {
  return n > 1 ? "x" : undefined;
}
async function later(n: number): Promise<number> {
  return n;
}
const opts: Opts = { name: "n", mode: "a" };
console.log(show(opts), pick(opts), maybe(2), await later(1));
"#;

/// Another module, with guards that constants hold and a literal that loses a field: each may take away
/// errors about other values than those of the program above.
const ELSEWHERE: &str = r#"
class Animal {
  constructor(public name: string) {}
}
class Dog extends Animal {
  age = 3;
}
const isDog = (a: Animal): a is Dog => a instanceof Dog;
const all: Animal[] = [new Animal("a"), new Dog("d")];
export function ages(): number {
  let sum = 0;
  for (const a of all) if (isDog(a)) sum += a.name.length;
  return sum + all.filter(isDog).length;
}
interface Size {
  a: number;
}
const more = { b: 2 };
export function sized(o: Size | undefined): number {
  const p = o ?? { a: 0, ...more };
  p.a += 1;
  return p.a;
}
"#;

/// An error about a value whose type is written is the same in every round: the program is not
/// checked again for it, nor for what a program without errors is checked again for.
#[test]
fn an_error_about_a_written_type_is_told_by_the_first_round() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("elsewhere.velt"), ELSEWHERE).unwrap();
    let uses =
        "import { ages, sized } from \"./elsewhere\";\nconsole.log(ages(), sized(undefined));\n";
    let with = |line: &str| {
        let main = format!("{uses}{WRITTEN}{line}\n");
        std::fs::write(dir.path().join("main.velt"), main).unwrap();
        check(dir.path(), "main.velt")
    };
    let (rounds, reports) = with("");
    assert!(!reports.contains("error: "), "{reports}");
    assert!(rounds.len() > 1, "one round without an error: {rounds:?}");
    for (line, says) in [
        (
            "show({ nam: \"n\", name: \"m\", mode: \"a\" });",
            "no field `nam` on type `Opts`",
        ),
        ("show({ mode: \"a\" });", "missing field `name` in `Opts`"),
        ("const s: string = maybe(2);", "mismatched types"),
        (
            "const m = maybe(2);\nconst s: string = m;",
            "mismatched types",
        ),
        ("console.log(maybe(2).length);", "may be undefined"),
        (
            "const m = maybe(2);\nconsole.log(m.length);",
            "may be undefined",
        ),
        ("show();", "takes 1 argument but 0 arguments were supplied"),
        (
            "maybe(1, 2);",
            "takes 1 argument but 2 arguments were supplied",
        ),
        ("const p: number = later(1);", "mismatched types"),
        ("console.log(opts.nam);", "no field `nam` on type `Opts`"),
        ("const s: string = opts.size;", "mismatched types"),
        ("show({ name: \"n\", mode: \"c\" });", "mismatched types"),
        (
            "show({ name: \"n\", mode: opts.name });",
            "mismatched types",
        ),
        ("const q = 1;\nconsole.log(q());", "is not callable"),
        (
            "type P = { a: string; b?: Opts };\nconst p: P = { a: \"x\" };\nconst s: string = p.b;",
            "mismatched types",
        ),
        (
            "type Maybe<T> = T | undefined;\nfunction one(): Maybe<string> {\n  return \"x\";\n}\nconst s: string = one();",
            "mismatched types",
        ),
        (
            "class C implements Opts {\n  name = \"x\";\n}\nconsole.log(new C().name);",
            "must have a field `mode",
        ),
    ] {
        let (rounds, reports) = with(line);
        assert!(reports.contains(says), "{line}: {reports}");
        assert_eq!(reports.matches("error: ").count(), 1, "{line}: {reports}");
        assert_eq!(rounds, ["first x1"], "{line} is checked again:\n{reports}");
    }
}

/// A valid program whose first round has an error about a value of a written type, which a guard
/// held by a constant takes away in the next, and one whose array is of the type expected only once its
/// literals keep their types: no error of theirs is told.
#[test]
fn an_error_about_a_written_type_that_a_later_round_takes_away_is_not_told() {
    let dir = tempfile::tempdir().unwrap();
    for program in [
        "const isText = (x: string | undefined): x is string => x !== undefined;\n\
         function maybe(n: number): string | undefined {\n  return n > 1 ? \"x\" : undefined;\n}\n\
         const m: string | undefined = maybe(2);\n\
         if (isText(m)) {\n  const s: string = m;\n  console.log(s.length, m.length);\n}\n",
        "const list = [\"a\" as const, \"b\" as const];\n\
         function take(d: (\"a\" | \"b\")[]): number {\n  return d.length;\n}\n\
         console.log(take(list));\n",
    ] {
        std::fs::write(dir.path().join("main.velt"), program).unwrap();
        let (_, reports) = check(dir.path(), "main.velt");
        assert!(!reports.contains("error: "), "{program}{reports}");
    }
}

/// Valid programs with a value whose type is written, but says something else in a round that keeps the
/// literal types: a class's field with a value for a type, and what `typeof` says of a constant.
#[test]
fn an_error_about_a_type_that_another_round_narrows_is_not_told() {
    let dir = tempfile::tempdir().unwrap();
    let kinds = "type D = \"l\" | \"r\";\nfunction dir(d: D): string {\n  return d;\n}\n\
                 class A {\n  kind = \"l\" as const;\n  k = 1 as const;\n}\nconst K = \"l\" as const;\n";
    for program in [
        "const a: A = new A();\nconsole.log(dir(a.kind));",
        "function mk(): A {\n  return new A();\n}\nconsole.log(dir(mk().kind));",
        "function go(a: A): string {\n  const k = a.kind;\n  return dir(k);\n}\nconsole.log(go(new A()));",
        "class B extends A {\n  n = 1;\n}\nfunction go(b: B): string {\n  return dir(b.kind);\n}\nconsole.log(go(new B()));",
        "class O {\n  b = new A();\n}\nfunction go(o: O): string {\n  return dir(o.b.kind);\n}\nconsole.log(go(new O()));",
        "function n(d: 1 | 2): number {\n  return d;\n}\nfunction go(a: A): number {\n  return n(a.k);\n}\nconsole.log(go(new A()));",
        "interface P {\n  k: typeof K;\n}\nfunction go(p: P): string {\n  return dir(p.k);\n}\nconst q: typeof K = K;\nconsole.log(go({ k: K }), dir(q));",
        "type Q = typeof K;\nconst q: Q = K;\nconsole.log(dir(q));",
        "type Q<T> = { v: T; k: typeof K };\nfunction go(p: Q<number>): string {\n  return dir(p.k);\n}\nconsole.log(go({ v: 1, k: K }));",
        "function give(): \"l\" {\n  return K;\n}\ntype R = ReturnType<typeof give>;\nconst r: R = give();\nconsole.log(dir(r));",
        "const a = new A();\nconst k: A[\"kind\"] = a.kind;\nconsole.log(dir(k));",
        "const o = { k: K };\nconst p: typeof o = o;\nconsole.log(dir(p.k));",
    ] {
        std::fs::write(dir.path().join("main.velt"), format!("{kinds}{program}\n")).unwrap();
        let (_, reports) = check(dir.path(), "main.velt");
        assert!(!reports.contains("error: "), "{program}\n{reports}");
    }
}

/// The round that keeps the literal types an error asks for has errors of its own (`"z"` where only
/// `"a"` goes then): the program is told of the one it has without them.
#[test]
fn an_error_that_a_kept_literal_makes_is_not_told() {
    let dir = tempfile::tempdir().unwrap();
    let lines =
        "const list = [\"a\" as const];\nconst all: (\"a\" | \"b\")[] = list;\nlist[0] = \"z\";\n\
                 console.log(all.length);\n";
    std::fs::write(dir.path().join("main.velt"), format!("{WRITTEN}{lines}")).unwrap();
    let (rounds, reports) = check(dir.path(), "main.velt");
    let tried = rounds.iter().any(|r| r.starts_with("literals not kept"));
    assert!(tried, "none was tried: {rounds:?}");
    assert_eq!(reports.matches("error: ").count(), 1, "{reports}");
    let at = WRITTEN.lines().count() + 2;
    assert!(reports.contains(&format!("main.velt:{at}:")), "{reports}");
}
