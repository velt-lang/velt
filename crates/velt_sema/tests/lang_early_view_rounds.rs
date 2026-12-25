//! Views are known once the bodies are checked (`view_refusal/early.rs`): a program that constructs
//! a `Proxy` takes no round more for them (#7066). The process-wide round counter
//! (`velt_sema::check_rounds`) counts the rounds of one program at a time: this file has one test.

mod common;

use common::programs::ok_src;

const PROXY: &str = "const p: any = new Proxy({} as any, { get: () => 3 });\nconsole.log(p.q);\n";

/// A view of an object of a class.
const VIEW: &str = r#"
interface Row { n: number; tag?: string }
class Out { n = 1; k = 2; }
const o = new Out();
const row = o as unknown as Row;
row.n = 5;
console.log(o.n);
"#;

/// A view that adds a field, which the hooks of such keys keep.
const ADDS: &str = r#"
type Small = { n: number };
type Wide = { n: number; tag?: string };
const o: Small = { n: 1 };
const w = o as unknown as Wide;
w.tag = "t";
console.log(JSON.stringify(o));
"#;

/// `in` of an interface with methods asks whether its objects may gain keys.
const ASKS: &str = r#"
interface Named { name(): string }
interface Tagged { tag?: string }
const it: Named = { name(): string { return "i"; } };
(it as unknown as Tagged).tag = "t";
console.log("tag" in it);
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

#[test]
fn views_take_no_round_in_a_program_that_constructs_a_proxy() {
    assert_eq!(rounds(&format!("{VIEW}{PROXY}")), 1);
    assert_eq!(rounds(&format!("{ADDS}{PROXY}")), 1);
    // Its bodies would be checked otherwise with views: the round is made.
    assert_eq!(rounds(&format!("{ASKS}{PROXY}")), 2);
    // Without a `Proxy` nearly every use of an `any` is.
    assert_eq!(rounds(VIEW), 2);
}
