//! A conversion that stops because a copy would lose a write (`Ctx::fills_stopped`) takes a round
//! more only where nothing else gives the program the member slots of `any`s: a program that reads
//! one itself has them in the next round too, which would be the same again (#7066).
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program at
//! a time: this file has one test.

mod common;

use common::programs::ok_src;

/// `s.a = …` would be lost in the copy, which stops.
const STOPPED: &str = r#"
type Small = { a: { n: number } };
class In { n = 1; k = 2; }
class Out { a = new In(); z = 1; }
function put(x: any): void { const s: Small = x; s.a = { n: 5 }; }
const o = new Out();
put(o);
console.log(o.a.n);
"#;

fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(src);
    velt_sema::check_rounds() - before
}

/// The conversion is checked before the only write, which is in a function after it.
const LATE: &str = include_str!("../../../tests/golden/lang/any_fill_stops_alone.velt");

#[test]
fn a_program_that_reads_a_member_takes_no_round_for_a_stopped_fill() {
    // The first, and the one without the slots only the fill asked for.
    assert_eq!(rounds(STOPPED), 2);
    assert_eq!(rounds(LATE), 2);
    // With the slots the copy would be made and lose the write without a word, so the object is a
    // view whose write stops (`Ctx::conversion_stops`): the second round makes that view, and no
    // third one takes the slots away.
    let read = format!("{STOPPED}const other: any = {{ q: 1 }};\nconsole.log(other.q);\n");
    assert_eq!(rounds(&read), 2);
    // A type with an optional field asks for the slots by itself.
    let optional = STOPPED.replace("{ a: { n: number } }", "{ a: { n: number }; b?: number }");
    assert_eq!(rounds(&optional), 2);
}
