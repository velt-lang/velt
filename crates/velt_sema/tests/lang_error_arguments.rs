//! A type argument that named the errors (`Promise<T, E>`) is reported once where it is written, and
//! nothing else is for it: the program is checked on as if it weren't there.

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

#[test]
fn an_error_argument_is_reported_once_and_alone() {
    let err = err_src(PROGRAM);
    let at = |l: &&str| l.contains(": error: ");
    let lines: Vec<&str> = err.lines().filter(at).collect();
    let takes = "type `Promise` takes 1 type argument(s) but 2 were supplied";
    let promises = lines.iter().filter(|l| l.contains(takes)).count();
    // One for each `Promise<_, Failed>` written, and the task scope's.
    assert_eq!(
        (promises, lines.len()),
        (PROGRAM.matches(", Failed>").count() - 1, promises + 1),
        "{err}"
    );
}
