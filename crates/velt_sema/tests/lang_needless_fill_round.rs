//! A conversion that stops because a copy would lose a write (`Ctx::fills_stopped`) takes no round of
//! its own: the slots only it asked for are taken back once the program's bodies are checked
//! (`view_refusal/early_fills.rs`), and a program that reads a member of an `any` itself has them in
//! the next round too, which would be the same again (#7066).
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program at
//! a time: this file has one test.

mod common;

use common::programs::ok_src;

/// `s.b = …` would be lost in the copy, and no view gives a pair of numbers as one with a string:
/// the conversion stops.
const STOPPED: &str = r#"
type Small = { t: [number, string]; b: number };
class Out { t: [number, number] = [1, 2]; b = 2; z = 1; }
function put(x: any): void { const s: Small = x; s.b = 5; }
const o = new Out();
put(o);
console.log(o.b);
"#;

/// `s.a = …` is a write that a view of the object tests (`view_refusal/tested.rs`).
const TESTED: &str = r#"
type Small = { a: { n: number } };
class In { n = 1; k = 2; }
class Out { a = new In(); z = 1; }
function put(x: any): void { const s: Small = x; s.a = { n: 5 }; }
const o = new Out();
put(o);
console.log(o.a.n);
"#;

/// `s.b = …` is a write no view makes (`b` is `readonly`): that stops, not the conversion.
const READONLY: &str = r#"
type Small = { a: { n: number }; b: number };
class In { n = 1; k = 2; }
class Out { a = new In(); readonly b = 2; z = 1; }
function put(x: any): void { const s: Small = x; s.b = 5; }
put(new Out());
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

/// As `TESTED`, the conversion checked before the only write, which is in a function after it.
const LATE: &str = include_str!("../../../tests/golden/lang/any_fill_stops_alone.velt");

#[test]
fn a_stopped_fill_takes_no_round() {
    let read = "const other: any = { q: 1 };\nconsole.log(other.q);\n";
    // Only the fill asked for the slots.
    assert_eq!(rounds(STOPPED), 1);
    assert_eq!(rounds(&format!("{STOPPED}{read}")), 1);
    // A type with an optional field asks for the slots by itself.
    let optional = STOPPED.replace("b: number }", "b: number; c?: number }");
    assert_eq!(rounds(&optional), 1);
    // The first, and the one that knows of the view.
    assert_eq!(rounds(TESTED), 2);
    assert_eq!(rounds(READONLY), 2);
    assert_eq!(rounds(LATE), 2);
    assert_eq!(rounds(&format!("{TESTED}{read}")), 2);
}
