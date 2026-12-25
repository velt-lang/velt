//! Warm reloads of a program whose functions were lowered by what others store.

use super::{Differential, Reload};

/// `deepEqual` hands its own arguments on, which lowering knows by the calls of the program at hand:
/// with those of the one before, what it may run was another answer after each reload, and the
/// program was lowered whole.
#[test]
fn an_edit_elsewhere_leaves_what_deep_equal_stores() {
    let lib = "export class B { m: Map<string, () => number> = new Map(); }
export function same(b: B, c: B): boolean { return deepEqual(b.m, c.m); }
export function put(b: B, c: B): void { b.m = c.m; }
";
    let main = "import { B, put, same } from \"./lib\";
function main() {
  const b = new B();
  const c = new B();
  if (process.argv.length > 99) { put(b, c); }
  console.log(label(1), same(b, c));
}
function label(n: number): string { return `v1 ${n > 0}`; }
";
    let mut d =
        Differential::start(&[("main.velt", main), ("lib.velt", lib)]).expect("the program builds");
    for to in ["v2 ${n > 0} ${n > 1}", "v3 ${n > 0}"] {
        let now = main.replace("v1 ${n > 0}", to);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert_eq!(d.whole, None);
    }
}
