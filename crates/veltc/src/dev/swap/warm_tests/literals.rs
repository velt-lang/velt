//! Edits of literals alone (velt_sema `kept_literals.rs`): the finished program of the version
//! before gets the new values, no pass run again. `Differential` compares each version with a cold
//! build.

use super::differential::{Differential, Reload};

/// `src` with each of `edits` made on top of the one before, reloaded; how many were taken as
/// edits of literals alone, one entry for each.
fn taken(src: &str, edits: &[(&str, &str)]) -> Vec<bool> {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let mut now = src.to_string();
    let mut out = vec![];
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let before = d.literals;
        let reloaded = d.reload(&[("main.velt", &now)]);
        assert!(matches!(reloaded, Reload::Warm), "{to}: {reloaded:?}");
        out.push(d.literals > before);
    }
    out
}

/// The last function of its file, whose length may change.
const DRAWN: &str = "type Box = { x: number; label: string; tags: string[] };
function own(s: string, n: number): string { return s + n; }
function main() {
  const draw = (n: number): string => `at ${n * 10} of ${100}`;
  const boxes: Box[] = [{ x: 1, label: \"one\", tags: [\"a\", \"b\"] }];
  let size = 12;
  size += 3;
  if (size > 20) throw new Error(\"too big\");
  console.log(own(\"width \", 40), draw(size), JSON.stringify(boxes));
}
";

#[test]
fn a_value_only_the_program_sees_is_a_literal_edit() {
    let edits = [
        ("* 10", "* 20"),
        ("${100}", "${1000}"),
        (" of ", " out of "),
        ("x: 1", "x: 250"),
        ("\"one\"", "\"the first one\""),
        ("\"b\"", "\"\""),
        ("size = 12", "size = 9"),
        ("size += 3", "size += 4"),
        ("\"width \", 40", "\"w=\", 4"),
        ("> 20", "> 30"),
    ];
    assert_eq!(taken(DRAWN, &edits), vec![true; edits.len()]);
}

/// Literal edits before and after another edit of the same body, and in two functions by turns:
/// each is compared with the version before it, not with the kept check.
#[test]
fn literal_edits_mix_with_others() {
    let edits = [
        ("* 10", "* 20"),
        ("size += 3;", "size += 3; size -= 1;"),
        ("size -= 1", "size -= 2"),
        ("size -= 2;", ""),
        ("* 20", "* 10"),
        ("size = 12", "size = 13"),
    ];
    let want = [true, false, true, false, true, true];
    assert_eq!(taken(DRAWN, &edits), want);
    let two = "function a(): number { return 1; }
function b(): string { return \"b\"; }
function main() { console.log(a(), b()); }
";
    let edits = [
        ("return 1", "return 2"),
        ("\"b\"", "\"c\""),
        ("return 2", "return 1"),
        ("\"c\"", "\"b\""),
    ];
    assert_eq!(taken(two, &edits), vec![true; 4]);
}

/// A literal the check or a pass reads: a key, an index, a pattern, a format, a literal type, an
/// argument of std's. The program is made again.
#[test]
fn a_literal_the_compiler_reads_is_no_literal_edit() {
    let bodies = [
        (
            "const o: any = { a: 1, b: 2 }; console.log(o[\"a\"]);",
            "o[\"a",
            "o[\"b",
        ),
        (
            "const o = { a: 1, b: 2 }; console.log(\"a\" in o);",
            "\"a\" in",
            "\"b\" in",
        ),
        (
            "const t: [number, number] = [1, 2]; console.log(t[0]);",
            "t[0",
            "t[1",
        ),
        ("console.log(\"%s\", \"x\");", "%s", "%o"),
        (
            "switch (Math.sign(3)) { case 1: console.log(\"p\"); }",
            "case 1",
            "case 2",
        ),
        (
            "const k: \"a\" | \"b\" = \"a\"; console.log(k);",
            "= \"a\"",
            "= \"b\"",
        ),
        ("console.log(\"x\".padStart(3, \"-\"));", "\"-", "\"+"),
    ];
    for (body, from, to) in bodies {
        let src = format!("function main() {{ {body} }}\n");
        let mut d = Differential::start(&[("main.velt", &src)]).expect("the program builds");
        assert!(src.contains(from), "{from}");
        // Warm or refused: `Differential` compares a warm one with the cold build.
        let _ = d.reload(&[("main.velt", &src.replacen(from, to, 1))]);
        assert_eq!(d.literals, 0, "{body}");
    }
}

/// A type made in the body is named by where it is: an edit that moves it takes the ordinary warm
/// way, one of the same length does not.
#[test]
fn a_literal_edit_moves_no_type() {
    let src = "interface Named { name: string; hello(): string }
function make(name: string): Named {
  const size = 1;
  return { name, hello() { return this.name + size; } };
}
function main() { const n: any = make(\"a\"); console.log(n.hello(), (n as Named).name); }
";
    assert_eq!(taken(src, &[("size = 1", "size = 2")]), [true]);
    let golden = super::golden("object_literal_this_interfaces");
    let edits = [
        ("this.inc(1)", "this.inc(18)"),
        ("\" (double \"", "\" (double !\""),
    ];
    let mut d = Differential::start(&[("main.velt", &golden)]).expect("the program builds");
    let mut now = golden;
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        // `Differential` compares a warm version with the cold build.
        d.reload(&[("main.velt", &now)]);
    }
}
