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
