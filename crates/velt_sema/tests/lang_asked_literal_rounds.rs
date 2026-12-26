//! A mismatch that a literal type would solve (`{ ...ROUND }` of an `as const`'s field) is checked with
//! that type before errors of proxies' traps or of calls through `any` are given up for it, one after
//! the other: they have nothing to do with it (`retries::asked_first`). The process-wide round counter
//! (`velt_sema::check_rounds`) counts the rounds of one program: this file has one test.

mod common;

use common::programs::{err_src, ok_src};

const PROGRAM: &str = r#"
type Way = { duration?: number; curve?: "linear" | "ease" };
function go(how: Way): string {
  return `${how.duration ?? 1} ${how.curve ?? "none"}`;
}
const ROUND = { duration: 1, curve: "linear" as const };
type Props = { name: string; size: number };
const p = new Proxy<Props>({ name: "a", size: 2 }, {
  get(t: any, k: string | symbol): any {
    if (k === "size") throw new RangeError("no size");
    return t[k];
  },
});
const o: any = {
  run: (n: number) => {
    if (n > 1) throw new TypeError("too many");
    return n;
  },
};
function size(): number {
  return p.size;
}
console.log(p.name, go({ ...ROUND, duration: 4 }), go({ ...ROUND, curve: "ease" }));
try {
  console.log(size());
} catch (e) {
  console.log("caught", String(e));
}
try {
  console.log(o.run(1), o.run(2));
} catch (e) {
  console.log("caught", String(e));
}
"#;

const BOTH: &str = r#"
type Dir = "ltr" | "rtl";
const dirs = ["ltr" as const, "rtl" as const];
function take(d: Dir[]): number { return d.length; }
function wide(d: string[]): number { d.push("w"); return d.length; }
console.log(take(dirs), wide(dirs));
"#;

#[test]
fn a_literal_type_asked_for_is_tried_before_anything_is_given_up() {
    let before = velt_sema::check_rounds();
    ok_src(PROGRAM);
    // 13, started over 4 times, when it is tried last.
    assert_eq!(velt_sema::check_rounds() - before, 3);
    // With an array that can't be both, the errors are those of the check without literal types.
    let e = err_src(&format!("{PROGRAM}{BOTH}"));
    for found in [
        "expected (Dir)[], found string[]",
        "expected \"ease\" | \"linear\" | undefined, found string",
    ] {
        assert!(e.contains(found), "{e}");
    }
}
