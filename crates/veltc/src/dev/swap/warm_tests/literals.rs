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

/// `gpuCode` gives a text made of the bodies of a `@gpu` function and of those it calls: a literal
/// edited in either is in that text too.
#[test]
fn a_literal_in_gpu_code_is_no_literal_edit() {
    let src = "import { gpu, gpuCode, index } from \"velt/gpu\";
function twice(x: f32): f32 { return x * 1.5; }
@gpu
function shade(xs: f32[], @index i: u32): void { xs[i] = twice(xs[i]) + 2.5; }
function main() { console.log(JSON.stringify(gpuCode(shade))); }
";
    // Of the same length, so that nothing after them moves; the last one is back at the start.
    let edits = [
        ("+ 2.5", "+ 7.5"),
        ("* 1.5", "* 3.5"),
        ("+ 7.5", "+ 2.5"),
        ("* 3.5", "* 1.5"),
    ];
    assert_eq!(taken(src, &edits), vec![false; edits.len()]);
}
