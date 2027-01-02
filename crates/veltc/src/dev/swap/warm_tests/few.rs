//! A save that changes values alone lowers the functions again that hold one or stand on its line, and no others of
//! the file (velt_vir `edited.rs`). `Differential` compares each version with a cold build, its lines too.

use super::differential::{Differential, Reload};

const PAGE: &str = "const LIMIT = 40;
class Row { name = \"row\"; at(n: number): string { return `${this.name} ${n}`; } }
function page(n: number): string[] {
  const gap = 12;
  const title = \"Title\";
  const parts = [1, 2, 3].map((v) => {
    const inner = () => `inner ${v}`;
    return inner();
  });
  const late = [4, 5].map((v) => `${title}: ${v * gap}`);
  const fail = (v: number): number => { if (v > LIMIT) throw new Error(\"too much\"); return v; };
  return [...parts, ...late, `${fail(n)}`];
}
const pair = () => \"left\"; const other = () => { if (LIMIT > 90) throw new Error(\"right\"); return \"r\"; };
function odd(n: number): number { if (n > 90) throw new Error(\"odd\"); return n; }
function outer(n: number): string {
  const word = \"word\"; const deep = (v: number): number => { if (v > 90) throw new Error(\"deep\"); return v; };
  const more = \"more\"; const add = (v: number, by = odd(n)) => v + by;
  const sum = () => {
    return add(1);
  };
  return `${word}${more}${deep(n)}${sum()}`;
}
function last(n: number): number { if (n > 90) throw new Error(\"last\"); return n; }
function main() {
  try { console.log(page(3).join(), new Row().at(last(2)), pair(), other(), outer(3)); } catch (e) { console.log(\"caught\", (e as Error).stack ?? \"\"); }
}
";

/// The functions of the page that a save of `from` to `to` lowers again.
fn again(from: &str, to: &str) -> Vec<String> {
    assert_eq!(PAGE.matches(from).count(), 1, "{from}");
    let mut d = Differential::start(&[("main.velt", PAGE)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &PAGE.replace(from, to))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert_eq!(d.literals, 1, "{to}");
    // (The tables of all functions are made at every save.)
    let out: Vec<String> = (d.again.iter().filter(|s| !s.starts_with("_Gfn")))
        .cloned()
        .collect();
    assert_eq!(d.whole, None, "{to}");
    // And back.
    assert!(matches!(d.reload(&[("main.velt", PAGE)]), Reload::Warm));
    out
}

/// Of functions lowered again those that are not `page` or in it, nor `main` and the module's variables, which have
/// code from all over the module.
fn others(again: &[String]) -> Vec<&String> {
    let known = |s: &&String| {
        ["_V4main", "_Gmodule_slot"]
            .iter()
            .any(|k| s.starts_with(k))
    };
    (again.iter())
        .filter(|s| !s.contains("page") && !known(s))
        .collect()
}

#[test]
fn a_text_lowers_its_function_again_and_those_around_it() {
    let all = again("LIMIT = 40", "LIMIT = 41").len();
    let one = again("`inner ${v}`", "`within ${v}`");
    assert!(others(&one).is_empty(), "{one:?} of {all}");
    // The third closure of `page` stands beside it.
    let beside = |s: &String| s.starts_with("_V4pageN17_7bclosure_23") && s.contains("_233_");
    assert!(!one.iter().any(beside), "{one:?}");
    assert!(all > 6, "a constant's readers are not known: {all}");
}

/// A value that stands in the closures that read it.
#[test]
fn a_constant_of_a_function_lowers_its_readers_again() {
    for (from, to) in [("gap = 12", "gap = 13"), ("\"Title\"", "\"Longer title\"")] {
        let out = again(from, to);
        assert!(others(&out).is_empty(), "{out:?}");
    }
}

/// What follows on the line has another column, which an error of it says.
#[test]
fn what_stands_on_the_line_of_a_text_is_lowered_again() {
    let out = again("\"left\"", "\"further left\"");
    assert!(out.iter().any(|s| s.contains("other")), "{out:?}");
    // A line more: every function after it is elsewhere.
    let out = again("`inner ${v}`", "`inner\n ${v}`");
    assert!(out.iter().any(|s| s.contains("last")), "{out:?}");
}

/// A function on the line of a text, and a default's value there, which stands in the calls.
#[test]
fn what_a_function_holds_from_the_line_of_a_text_is_lowered_again() {
    let out = again("\"word\"", "\"a longer word\"");
    assert!(!out.iter().any(|s| s.contains("page")), "{out:?}");
    // `Differential` compares the lines of `sum`, which has the default's.
    let out = again("\"more\"", "\"some more\"");
    assert!(!out.iter().any(|s| s.contains("page")), "{out:?}");
}
