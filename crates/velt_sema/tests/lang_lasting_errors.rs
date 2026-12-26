//! A program with an error, whose calls through `any` throw and which makes a union's view of an
//! `any`: a check that turns those off one after another, each time from the start, takes as many
//! rounds for each. An error of the first round that is there with everything off too is the
//! program's in all of them, so only that check follows (#5221, `rounds::lasting_errors`).
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::{load_src, ok_src};

const PROGRAM: &str = r#"
function thrower(s: string): string {
  if (s.length > 0) throw new Error("no");
  return s;
}
function call(f: any): string { return f("x"); }
interface A { readonly t: "a"; run(): string; a: number }
interface B { readonly t: "b"; run(): string; b: string }
function view(x: any): A | B { return x as A | B; }
const h: any = thrower;
interface Shape { kind: string; size: number }
const p = new Proxy<Shape>({ kind: "a", size: 1 }, {
  get(t, k) {
    if (k === "size") throw new Error("size");
    return (t as any)[k];
  },
});
try { console.log(p.size); } catch (e) { console.log("caught"); }
try { console.log(call(h)); } catch (e) { console.log("caught"); }
const o: any = { t: "a", a: 1, run() { return "run"; } };
console.log(view(o).run());
"#;

#[test]
fn an_error_that_lasts_starts_the_check_over_once() {
    let before = velt_sema::check_rounds();
    // Arrays of different elements: not an error known to be the same in every round.
    let lasting = "const texts = [\"a\"];\nconst wrong: number[] = texts;\n";
    let (_, diags) = load_src(&format!("{PROGRAM}{lasting}")).check();
    let rounds = velt_sema::check_rounds() - before;
    let errors: Vec<&str> = (diags.iter().filter(|d| d.is_error()))
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(errors, ["mismatched types"]);
    assert_eq!(rounds, 5, "more when each is turned off by itself");

    // One that is the same in every round (`settled_errors`) needs no check with everything off.
    let before = velt_sema::check_rounds();
    let settled = "const wrong: number = \"text\";\n";
    let (_, diags) = load_src(&format!("{PROGRAM}{settled}")).check();
    assert_eq!(diags.iter().filter(|d| d.is_error()).count(), 1);
    assert_eq!(velt_sema::check_rounds() - before, 2);

    // Without the error, and with one that only the first round reports (a class no error set
    // holds before the rounds find what the trap throws): no check with everything off.
    ok_src(PROGRAM);
    ok_src(include_str!(
        "../../../tests/golden/lang/proxy_trap_error_closures.velt"
    ));

    // An error about what is thrown lasts too, until the calls through `any` are off: nor for it.
    let before = velt_sema::check_rounds();
    ok_src(include_str!(
        "../../../tests/golden/lang/any_call_fn_type_named.velt"
    ));
    assert_eq!(velt_sema::check_rounds() - before, 3);

    // Errors that a check with other types for some literals takes away: nor for them.
    let asked = include_str!("../../../tests/golden/lang/predicate_const_arrows_asked.velt");
    let calls = r#"
function thrower(s: string): string { if (s.length > 0) throw new Error("no"); return s; }
function call(f: any): string { return f("x"); }
const h: any = thrower;
try { console.log(call(h)); } catch (e) { console.log("caught"); }
"#;
    let before = velt_sema::check_rounds();
    ok_src(&format!("{asked}{calls}"));
    assert_eq!(velt_sema::check_rounds() - before, 4);
}
