//! Warm reloads of edits that change whether a function only returns tuples it made.

use super::{Differential, Reload};

/// Whether a function only returns tuples it has just made (velt_vir `plain_tuples.rs`) is read where
/// callers in other files were lowered, also through a function between them that isn't edited: they
/// don't test what they get for being a view. An edit that changes it, either way, lowers the program
/// whole.
#[test]
fn an_edit_changing_whether_a_returned_tuple_may_be_a_view_lowers_whole() {
    let main = "import { pair } from \"./lib\";
import { via } from \"./via\";
type Box = { at: [number, number]; name?: string };
function main() {
  const held: any = { at: [1, 2], z: 1 };
  const box = held as Box;
  const [a, b] = via(5);
  const p = pair(6);
  console.log(a, b, p[0], pair(7)[1], box.at[0]);
}
";
    let via = "import { pair } from \"./lib\";
export function via(x: number): [number, number] { return pair(x); }
";
    let made = "const src: any = [71, 72, 73];
export function pair(x: number): [number, number] {
  const other = src as [number, number];
  src[0] = x * 100;
  return x < 0 ? [other[0], x] : [x, x + 1];
}
";
    let given = made.replace(
        "return x < 0 ? [other[0], x] : [x, x + 1];",
        "return other;",
    );
    for (from, to) in [(made, given.as_str()), (given.as_str(), made)] {
        let files = [("main.velt", main), ("lib.velt", from), ("via.velt", via)];
        let mut d = Differential::start(&files).expect("the program builds");
        let out = d.reload(&[("lib.velt", to)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let whole = d.whole.clone().unwrap_or_default();
        assert!(whole.contains("only returns tuples it made"), "{whole:?}");
        assert!(matches!(d.reload(&[("lib.velt", from)]), Reload::Warm));
    }
}

/// A caller in another file that takes a returned pair apart calls the instance that returns its
/// elements (velt_vir `apart_returns.rs`), which only a function that returns nothing but literals
/// has.
#[test]
fn an_edit_changing_whether_a_function_returns_only_literals_lowers_whole() {
    let main = "import { pair } from \"./lib\";
type Box = { at: [number, number]; name?: string };
function main() {
  const held: any = { at: [1, 2], z: 1 };
  const box = held as Box;
  const [a, b] = pair(5);
  console.log(a, b, box.at[0]);
}
";
    let literal = "export function pair(x: number): [number, number] {
  return [x, x + 1];
}
";
    let held = literal.replace(
        "return [x, x + 1];",
        "const p: [number, number] = [x, 1]; return p;",
    );
    for (from, to) in [(literal, held.as_str()), (held.as_str(), literal)] {
        let mut d = Differential::start(&[("main.velt", main), ("lib.velt", from)])
            .expect("the program builds");
        let out = d.reload(&[("lib.velt", to)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let whole = d.whole.clone().unwrap_or_default();
        assert!(whole.contains("only returns tuple literals"), "{whole:?}");
        assert!(matches!(d.reload(&[("lib.velt", from)]), Reload::Warm));
    }
}
