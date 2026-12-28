//! A returned literal with accessors whose function is checked again with its inferred result
//! (`body/expr/union_context.rs`, `own_member`) starts no round: refused, it had a program checked
//! again and again with less of what throws, up to 68 times.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program at
//! a time: this file has one test.

mod common;

use common::programs::ok_src;

const GOLDEN: &str =
    include_str!("../../../tests/golden/lang/returned_accessors_checked_again.velt");

/// The function's result is asked for while its body is checked, by what the closure in it throws.
const RETURNED: &str = r#"
const IDLE = { state: "idle", stop: () => 0 };
function use(depth: number) {
  if (depth === 0) return IDLE;
  const below = [depth - 1].map((d) => told(d)).join("");
  return { get state() { return "ready" + below; }, stop: () => 1 };
}
function told(depth: number): string { const v: any = use(depth); return String(v.state); }
console.log(told(2));
"#;

/// A module constant asks for the object of each class, and `Tools.told` leads to `use`.
const FROM_CLASS: &str = r#"
class Tools { static told(v: any): string { return told(v.depth); } }
function text(v: any): boolean { return v.constructor === String; }
const PLAIN = [text("a"), text(new Tools())];
console.log(PLAIN.join());
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

#[test]
fn a_returned_literal_with_accessors_starts_no_round() {
    assert_eq!(rounds(RETURNED), 1);
    let without = RETURNED.replace("get state() { return \"ready\" + below; }", "state: below");
    let class = |body: &str| rounds(&format!("{body}{FROM_CLASS}"));
    assert_eq!(class(RETURNED), class(&without));
    // The first, and the one that knows what may be frozen.
    assert_eq!(rounds(GOLDEN), 2);
}
