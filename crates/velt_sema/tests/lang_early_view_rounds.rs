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

/// The getter may throw, which its views can't: known early too, or they would be refused at the end
/// and the check start over.
const THROWS: &str = r#"
interface Row { n: number }
class Deep { constructor(public by: number) {} get(): number { if (this.by > 2) throw new RangeError("deep"); return this.by; } }
class Out { d = new Deep(1); get n(): number { return this.d.get(); } set n(v: number) { this.d.by = v; } }
const o = new Out();
const row = o as unknown as Row;
row.n = 2;
console.log(o.n);
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

#[test]
fn views_take_no_round_in_a_program_that_constructs_a_proxy() {
    // The setting that turns the early views off brings the round back.
    if std::env::var("VELT_VIEWS_ROUND").is_ok_and(|v| v == "1") {
        return;
    }
    assert_eq!(rounds(&format!("{VIEW}{PROXY}")), 1);
    assert_eq!(rounds(&format!("{ADDS}{PROXY}")), 1);
    // Nor one for what is thrown, which is of one type.
    assert_eq!(rounds(&format!("{THROWS}{PROXY}")), 1);
    // Its bodies would be checked otherwise with views: the round is made.
    assert_eq!(rounds(&format!("{ASKS}{PROXY}")), 2);
    // Without a `Proxy` nearly every use of an `any` is.
    assert_eq!(rounds(VIEW), 2);
}
