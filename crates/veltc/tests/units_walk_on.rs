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

#[test]
fn a_walk_that_goes_on_ends_where_one_from_the_roots_does() {
    let dir = test_dir::TestDir::new();
    let views = (VIEWS_FOUND_LATE, "{\"y\":1,\"s\":5,\"z\":1} 1\n");
    for (src, want) in [(READS_ANY, "1\n"), (READONLY, "2 n\n"), views] {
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
