//! The kept check's answer to which views of objects a program may make, taken by a save that says nothing new
//! about them (velt_sema `view_refusal/kept.rs`). `Differential` compares each version with a cold build; a debug
//! compiler looks for the views of the whole program beside it.

use super::differential::{Differential, Reload};

/// Objects written through a view and beside it, one seen as another type in generic code, one held as `any`.
const SRC: &str = "type P = { a: number; b: string; c?: number }; type V = { a: number };
type W = { a: number; d?: string };
function view(p: P): void { const v = p as unknown as V; v.a = 5; console.log(p.a, v.a, p.b); }
function write(p: P): void { p.a = 6; p.c = 1; }
function held(p: P): void { const x: any = p; x.a = 9; console.log(x.a, p.a); }
function wide(p: P): void { const w = p as unknown as W; console.log(w.a, w.d === undefined); }
function far(p: P): number { let n = 1; return n + p.a; }
function main() {
  const p: P = { a: 1, b: \"b\" };
  view(p); write(p); held(p); wide(p);
  console.log(far(p), p.a, p.b, p.c);
}
";

/// Each of `edits`, one after another, of [`SRC`]: why the views of the whole program were looked for, where they
/// were.
fn asked(edits: &[(&str, &str)]) -> Vec<Option<&'static str>> {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    (edits.iter())
        .map(|(from, to)| {
            assert!(SRC.contains(from), "{from}");
            let out = d.reload(&[("main.velt", &SRC.replacen(from, to, 1))]);
            assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
            let kept = d.kept.as_ref().expect("kept");
            kept.views_over_the_whole_program()
        })
        .collect()
}

#[test]
fn a_save_that_says_nothing_new_of_views_takes_the_answer() {
    let edits = [
        ("return n + p.a;", "n += p.a; return n * 2;"),
        ("return n + p.a;", "p.a = 7; return n + p.a;"),
        ("v.a = 5;", "v.a = 5; v.a += 1;"),
        (
            "console.log(w.a, w.d === undefined);",
            "console.log(w.a + 1, w.d === undefined);",
        ),
        ("p.a = 6;", "if (p.a > 5) { p.a = 6; }"),
    ];
    assert_eq!(asked(&edits), vec![None; edits.len()]);
}

/// The first write of a field, and the last one taken out: the program is asked, and runs as built cold.
#[test]
fn a_field_written_first_or_no_longer_is_asked_of_the_program() {
    let edits = [
        ("return n + p.a;", "p.b = \"y\"; return n + p.a;"),
        ("p.c = 1;", "console.log(p.c);"),
    ];
    let why = asked(&edits);
    assert!(why.iter().all(Option::is_some), "{why:?}");
}

/// What was parsed and cast is a copy where nothing else sees it, and a view where something does. No function
/// says anything new with the edit: another casts one too, and another writes the field.
#[test]
fn a_parsed_record_that_is_seen_again_after_its_cast_is_found() {
    let src = "type V = { a: number };
function parse(s: string): number { const w = JSON.parse(s); return (w as V).a; }
function show(x: any): void { console.log(x); }
function write(v: V): void { v.a = 5; }
function far(s: string): void { const w = JSON.parse(s); const v = w as V; console.log(v.a); }
function main() { write({ a: 1 }); show(1); const s = \"{\\\"a\\\":1}\"; console.log(parse(s)); far(s); }
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let same = src.replacen("console.log(v.a);", "console.log(v.a + 1);", 1);
    let out = d.reload(&[("main.velt", &same)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let kept = d.kept.as_ref().expect("kept");
    assert_eq!(kept.views_over_the_whole_program(), None);
    let seen = src.replacen("console.log(v.a);", "console.log(v.a); show(w);", 1);
    let out = d.reload(&[("main.velt", &seen)]);
    let told = format!("{out:?}");
    assert!(told.contains("other views of objects"), "{told}");
}
