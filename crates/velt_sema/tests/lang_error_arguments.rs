//! A type argument that named the errors (`Promise<T, E>`) is left out with one warning a file, and
//! nothing else is said of it: the program is checked as if it weren't there.

mod common;

use common::programs::err_src;

/// The type is used through an alias, an interface, a field's type argument and a generic call, each
/// of which had errors of its own that only followed.
const PROGRAM: &str = "import { TaskScope, taskScope } from \"velt/task\";
class Failed extends Error {}
type Loader = (id: string) => Promise<string, Failed>;
interface Store { load(id: string): Promise<string, Failed>; }
class Mem implements Store {
  cache: Map<string, Promise<string, Failed>> = new Map();
  async load(id: string): Promise<string, Failed> { return id; }
}
async function use(s: Store, f: Loader): Promise<number, Failed> {
  return (await s.load(\"a\")).length + (await f(\"b\")).length;
}
async function main() {
  const f: Loader = async (id: string): Promise<string, Failed> => id;
  const all = await Promise.all([use(new Mem(), f), use(new Mem(), f)]);
  console.log(all[0] + 1);
  await taskScope<number, Failed>(async (scope: TaskScope): Promise<number> => 1);
}
";

/// The places of the merged warning in `err`: the first one's and the others it counts.
fn places(err: &str) -> usize {
    let warned = |l: &&str| l.contains("warning: no type names its errors any more");
    let mut lines = err.lines().filter(warned);
    let line = lines.next().unwrap_or_else(|| panic!("no warning: {err}"));
    assert_eq!(lines.next(), None, "{err}");
    let others = line.split("and in ").nth(1);
    1 + others.map_or(0, |o| o.split(' ').next().unwrap().parse().unwrap())
}

#[test]
fn an_error_argument_is_warned_of_once_a_file() {
    let err = err_src(&format!("{PROGRAM}\nconst wrong: number = \"\";\n"));
    // Each `Promise<_, Failed>` written, and the task scope's.
    assert_eq!(places(&err), PROGRAM.matches(", Failed>").count(), "{err}");
    // Nothing else is said but for the line that is wrong.
    let errors = err.lines().filter(|l| l.contains(": error: ")).count();
    assert_eq!(errors, 1, "{err}");
}

/// The same place counts once, however often it is resolved: an alias's type is at each use.
#[test]
fn a_place_counts_once() {
    let err = err_src(
        "class Failed extends Error {}
type Read = Promise<number, Failed>;
async function a(x: Read): Promise<number> { return await x; }
async function b(x: Read, y: Read): Promise<number> { return (await x) + (await y); }
const wrong: number = \"\";
function main() { console.log(a, b); }",
    );
    assert_eq!(places(&err), 1, "{err}");
}

/// What is no error there is left out too, and so is a type parameter that something else says: the
/// warning says what is thrown now.
#[test]
fn what_is_no_error_is_warned_of_too() {
    let thrown = "what is thrown is an `Error` from now on";
    for (arg, no_error, program) in [
        (
            "Promise<number, string>",
            true,
            "async function f(): Promise<number, string> { return 1; }",
        ),
        (
            "Promise<number, Failed | string>",
            true,
            "async function f(): Promise<number, Failed | string> { return 1; }",
        ),
        (
            "Promise<T, E>",
            true,
            "function f<T, E>(p: Promise<T, E>, e: E): void {}",
        ),
        (
            "Promise<T, E>",
            true,
            "type Load<T, E> = { f: () => Promise<T, E>; last: E };",
        ),
        (
            "Promise<number, Failed>",
            false,
            "async function f(): Promise<number, Failed> { return 1; }",
        ),
    ] {
        let said = err_src(&format!(
            "class Failed extends Error {{}} {program} function main() {{}} const wrong: number = \"\";"
        ));
        assert!(said.contains("no type names its errors"), "{arg}: {said}");
        assert_eq!(said.contains(thrown), no_error, "{arg}: {said}");
        let errors = said.lines().filter(|l| l.contains(": error: ")).count();
        assert_eq!(errors, 1, "{arg}: {said}");
    }
}

/// A type parameter of a type that only names errors: the warning is at the declaration, whatever is given
/// for it, and what is given is an error.
#[test]
fn a_type_parameter_of_a_type_may_name_errors() {
    let types = "class Failed extends Error {}
class Other extends Error {}
type Load<T, E> = (n: number) => Promise<T, E>;
type Loads<E> = { all: Load<number, E>[] };
interface Store<E> { load: Load<string, E>; get(): Promise<number, E>; }
class Kept<E> {
  constructor(public p: Promise<number, E>) {}
  me(): Kept<E> { return this; }
}
";
    let used = "function f(a: Loads<Failed>, s: Store<never>, k: Kept<Failed>): Kept<Other> { return k.me(); }
function g<E>(l: Load<number, E>, k: Kept<E>): void { const a: Kept<E> = new Kept(k.p); const b: Kept<E> = new Kept<Other>(k.p); }
function main() {}
const wrong: number = \"\";
";
    let err = err_src(&format!("{types}{used}"));
    assert_eq!(places(&err), 3, "{err}");
    let errors = err.lines().filter(|l| l.contains(": error: ")).count();
    assert_eq!(errors, 1, "{err}");

    // Whatever is given is taken, as before.
    let err = err_src(&format!(
        "{types} function f(a: Loads<string>): void {{}} function main() {{}} const wrong: number = \"\";"
    ));
    assert_eq!(places(&err), 3, "{err}");
    assert_eq!(err.matches(": error: ").count(), 1, "{err}");
}

/// A function's own that must extend a class is that class, and one is found through a namespace.
#[test]
fn a_constrained_type_parameter_is_its_constraint() {
    let err = err_src(
        "class Failed extends Error { code = 5; }
type Load<E> = (n: number) => Promise<number, E>;
namespace Kit { export type Read<E> = (n: number) => Promise<number, E>; }
type All<E> = { r: Kit.Read<E> };
async function run<E extends Failed>(p: Promise<number, E>): Promise<number, E> { return await p; }
async function via<E extends Failed>(l: Load<E>): Promise<number, E> { return await l(1); }
async function read<E>(l: Kit.Read<E>): Promise<number> { return await l(1); }
async function main() {
  const l: Load<Failed> = async (n) => n;
  const a: All<Failed> = { r: l };
  console.log(await run(Promise.resolve(2)), await run<Failed>(l(1)), await via(l), await via<Failed>(l), await read(a.r));
}
const wrong: number = \"\";",
    );
    assert_eq!(places(&err), 5, "{err}");
    assert_eq!(err.matches(": error: ").count(), 1, "{err}");
}

/// One that passes its parameter on to a type that keeps a value of it names no error, nor does one of a
/// method that hides the class's.
#[test]
fn a_type_parameter_passed_on_as_a_value_names_no_error() {
    let thrown = "what is thrown is an `Error` from now on";
    for (program, value) in [
        (
            "type Box<E> = { v: E }; type A<E> = { b: Box<E>; p: Promise<number, E> };",
            true,
        ),
        (
            "class C<E> { p: Promise<number, E> | null = null; own<E>(e: E): E { return e; } }",
            false,
        ),
        (
            "class C<E> { p: Promise<number, E> | null = null; keep(e: E): void {} }",
            true,
        ),
        (
            "type A<E> = { p: Promise<number, E>; f: <E>(e: E) => E };",
            false,
        ),
    ] {
        let err = err_src(&format!(
            "{program} const wrong: number = \"\"; function main() {{}}"
        ));
        assert_eq!(places(&err), 1, "{program}: {err}");
        assert_eq!(err.contains(thrown), value, "{program}: {err}");
        assert_eq!(err.matches(": error: ").count(), 1, "{program}: {err}");
    }
}
