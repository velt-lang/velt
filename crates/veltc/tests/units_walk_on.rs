//! The walk that finds which of std's code a program has goes on from the last one's end when a
//! pass asks again (velt_sema `lazy_std/live_units.rs`). It ends where a walk from the roots does,
//! which `VELT_UNITS_WALK_CHECK` compares: a difference stops the compiler.

mod no_window;
mod test_dir;

/// `velt <command> main.velt` in `dir` by units, std's unit kept there, comparing the walks.
fn velt(dir: &std::path::Path, command: &str) -> std::process::Command {
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.args([command, "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_WALK_CHECK", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    velt
}

/// A member read of an `any` has a pass ask again after the program's types are erased
/// (velt_sema `readonly::erase`), which leaves std's `ErrorOptions` the object type
/// `{ cause?: unknown }`: the walk that went on didn't have that one.
const READS_ANY: &str = "const x: any = { a: 1 };\nconsole.log(x.a);\n";

/// As [`READS_ANY`], with read-only types of the program's own among those erased.
const READONLY: &str = r#"interface Point {
  readonly at: readonly number[];
  readonly next?: Readonly<{ name: string }>;
}
const p: Point = { at: [1, 2], next: { name: "n" } };
const held: any = p;
try {
  throw new Error("e", { cause: held.next });
} catch (e) {
  console.log(held.at.length, (e as any).cause.name);
}
"#;

/// Programs whose check, which nothing lowers, asks again after something changed: a method is made
/// for a class that is live already (`Error`'s text), and bodies of std's are checked for the
/// program, one of them on the way to what another throws (`JSON.stringify` of an `unknown`). An
/// async closure that turns out to share its captures starts no transfer any more; and a type that
/// grows with a type parameter has the walk asked for when the program's code is gone already.
const CHECKED: &[&str] = &[
    "console.log(String(new Error(\"x\")));\n",
    "console.log(JSON.stringify({ a: 1 }));\n",
    "function f(x: unknown): string { return JSON.stringify(x); }\nconsole.log(f(1));\n",
    "async function f(x: unknown): Promise<string> { return String(x) + JSON.stringify(x); }\n\
     console.log(await f(1));\n",
    "async function g(x: () => Promise<string>): Promise<void> { console.log(await x()); }\n\
     const a: any = 2;\nawait g(async () => `${a ** a}`);\n",
    GROWS,
];

const GROWS: &str = r#"type Falsy = "";
type KeyJson = number | [];
type KeyTuple = [];
interface Ref<A = KeyTuple, R = unknown> { (...args: A): R | Promise<R>; __key: string }
function useData<A, R>(key: () => [Ref<A, >, ...A] | Falsy): string;
function useData(key: string): string;
function useData(keyArg: string | (() => readonly unknown[] | Falsy)) { return ""; }
const add: Ref<[number], > = Object.assign((n: number) => 1, { __key: "" });
console.log(useData<[number], number>(() => [add, 2]));
"#;

#[test]
fn a_check_s_walk_that_goes_on_ends_where_one_from_the_roots_does() {
    let dir = test_dir::TestDir::new();
    for src in CHECKED {
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = velt(dir.path(), "check").output().unwrap();
        let err = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{src}\n{err}");
    }
}

/// The check of a lock's callback has its body out of the program while it asks (which classes
/// extend one): the answer kept has what only the callback calls, `WeakMap.set` here.
#[test]
fn a_walk_asked_for_while_a_body_is_out_keeps_what_it_calls() {
    let dir = test_dir::TestDir::new();
    let src = "class K { n: number = 1; }\nclass Box { ks: K[] = []; }\n\
               const m = shared(new Mutex<Box>(new Box()));\nconst wm = new WeakMap<K, K>();\n\
               const keep = new K();\nm.with((v) => { for (const k of v.ks) wm.set(k, keep); });\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let ran = velt(dir.path(), "check").output().unwrap();
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(1), "{err}");
    assert!(err.contains("cannot use the weak collection"), "{err}");
}

/// An implementation is made late, for a type and an interface the walk has already: in a program
/// with an error, which is the only thing the check says.
#[test]
fn a_walk_that_goes_on_has_the_implementations_made_since() {
    let dir = test_dir::TestDir::new();
    let src = "function set<P>(props: P & { extra: string | number }): void { props.extra = 3; }\n\
               const o: { extra: string } = { extra: \"a\" };\nset<{ extra: string }>(o);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let ran = velt(dir.path(), "check").output().unwrap();
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(1), "{err}");
    assert!(
        err.contains("writes `extra` as a member") && !err.contains("ICE"),
        "{err}"
    );
}

/// The callback of `reg` reads `n` too early: that it throws a `ReferenceError` is a type argument of
/// `map` once the build has erased the types, and `show` prints values of any type argument.
const THROWS_AS_ARGUMENT: &str = r#"function show<T>(xs: T[]): void {
  console.log(xs);
}
const fs: (() => string)[] = [];
function reg(f: () => string): number {
  return fs.push(f);
}
const n: number = reg(() => `n is ${n}`);
show(fs.map((f) => f()));
"#;

/// `Meta` is written as an object of another record type, which is one with it once erased and may
/// hold any object then: one on a cycle, whose collector the build has settled it doesn't need.
const RECORD_ERASED: &str = r#"interface Meta {
  name?: string;
  [key: string]: unknown;
}
const m: Meta = { name: "a", content: "b" };
m["self"] = m;
console.log(m["self"] === m);
"#;

/// That the program has views is found once its bodies are checked, after a walk, which adds no
/// definition: from then on a spread of a view has the keys the object has beside its type's, and
/// the JSON code the compiler writes for it lists them.
const VIEWS_FOUND_LATE: &str = r#"type D = { y: number };
const a: any = { y: 1, s: 5 };
const d: D = a;
const e = { ...d, z: 1 };
const px = new Proxy(d, {});
console.log(JSON.stringify(e), px.y);
"#;

/// The error a method throws is known once inference has run, after a walk: what reports it uncaught
/// is for the walk the program's build starts with.
const THROWS_FOUND_LATE: &str = r#"class Code {
  value: u32 = 1;
}
interface Task {
  run(): void throws Code;
}
class Quiet implements Task {
  run(): void {}
}
new Quiet().run();
console.log("done");
"#;

/// `Kind` is `string | symbol` once the build has erased it, which holds no object: before, a walk
/// had a value of it be a view and break lines.
const UNION_RENAMED: &str = r#"const FLUSH = Symbol("flush");
type Kind = string | typeof FLUSH;
type Suspend = { p: number } | typeof FLUSH;
function kind(t: any): string {
  const k = t as Kind;
  return `tag ${k}`;
}
function step(x: symbol): string {
  const s = x as Suspend;
  return s === FLUSH ? "flush" : `p ${s.p}`;
}
console.log(step(FLUSH));
"#;

/// The build gives the options' type, which has a `signal`, the name of an equal type of std's.
const OPTIONS_RENAMED: &str = r#"class Source {
  listen(o?: AddEventListenerOptions | boolean): string {
    return typeof o;
  }
}
const s: any = new Source();
console.log(s.listen(true), s.listen({ once: true }));
"#;

#[test]
fn a_walk_that_goes_on_ends_where_one_from_the_roots_does() {
    let dir = test_dir::TestDir::new();
    let views = (VIEWS_FOUND_LATE, "{\"y\":1,\"s\":5,\"z\":1} 1\n");
    let throws = (THROWS_FOUND_LATE, "done\n");
    let union = (UNION_RENAMED, "flush\n");
    let argument = (THROWS_AS_ARGUMENT, "[ 'n is 1' ]\n");
    let record = (RECORD_ERASED, "true\n");
    let options = (OPTIONS_RENAMED, "boolean object\n");
    let (any, readonly) = ((READS_ANY, "1\n"), (READONLY, "2 n\n"));
    for (src, want) in [
        any, readonly, views, throws, union, argument, record, options,
    ] {
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = velt(dir.path(), "run").output().unwrap();
        let err = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{src}\n{err}");
        let out = String::from_utf8_lossy(&ran.stdout).replace('\r', "");
        assert_eq!(out, want, "{src}\n{err}");
    }
}

/// The adapter of a function field an `any` is given may throw what the function does, a value that is
/// no `Error` too: found after `Error` was, which then has the class of such a value beside it.
#[test]
fn a_walk_that_goes_on_has_the_class_of_a_thrown_value() {
    let dir = test_dir::TestDir::new();
    let src = "const x: any = 5;\nconst o = x as { a: number; f: (n: number) => string };\n\
               console.log(o.a);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let ran = velt(dir.path(), "run").output().unwrap();
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(1), "{err}");
    assert!(
        err.contains("Uncaught TypeError") && !err.contains("ICE"),
        "{err}"
    );
}

/// Which variables of its modules a program initializes is told after a walk. One of a package that
/// no code reads is among them, with what its initializer reaches of std.
#[test]
fn a_walk_asked_again_has_a_package_s_variables_that_nothing_reads() {
    let dir = test_dir::TestDir::new();
    let files = [
        (
            "package.velt",
            "import type { Package } from \"velt/package\";\n\
             export const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  \
             dependencies: { names: { path: \"names\" } },\n};\n",
        ),
        (
            "names/package.velt",
            "import type { Package } from \"velt/package\";\n\
             export const pkg: Package = { name: \"names\", version: \"0.1.0\" };\n",
        ),
        (
            "names/src/lib.velt",
            "class Names {\n  private all = new Map<string, any>();\n  \
             add(name: string): void {\n    this.all.set(name, name);\n  }\n}\n\
             const names = new Names();\n\
             export function add(name: string): void {\n  names.add(name);\n}\n\
             export function twice(n: number): number {\n  return n * 2;\n}\n",
        ),
        (
            "main.velt",
            "import { twice } from \"names\";\nconsole.log(twice(2));\n",
        ),
    ];
    std::fs::create_dir_all(dir.path().join("names/src")).unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let ran = velt(dir.path(), "run").output().unwrap();
    let err = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{err}");
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).trim_end(),
        "4",
        "{err}"
    );
}
