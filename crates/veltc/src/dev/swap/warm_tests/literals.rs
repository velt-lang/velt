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

/// In the functions a module constant or a static field is made of, whose own value is made again:
/// it may be put where it is read.
#[test]
fn a_literal_in_the_function_of_a_constant_is_a_literal_edit() {
    let src = "function twice(f: () => number): () => number { return () => f() * 2; }
class C { static readonly at = (x: number): string => `at ${x + 1}`; }
const LIMIT = 10;
const near = (n: number): string => `near ${n * 3}`;
const doubled = twice(() => { let n = 4; return n; });
function main() { console.log(C.at(1), near(LIMIT), doubled()); }
";
    let edits = [
        ("n * 3", "n * 5"),
        ("near $", "very near $"),
        ("let n = 4", "let n = 44"),
        ("x + 1", "x + 2"),
        ("`at $", "`is at $"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
    // The value itself goes the longer way: warm or cold, but never as a changed literal.
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    d.reload(&[("main.velt", &src.replace("LIMIT = 10", "LIMIT = 12"))]);
    assert_eq!(d.literals, 0);
}

/// A warning elsewhere in the program is given again with the new values (`Differential` compares
/// what each version says too), and one that an edit ended is not.
#[test]
fn a_program_that_warns_takes_literal_edits() {
    let src = "function main() { console.log(f(), g()); }
function f(x?: number): number {
  if (x === null) return 1;
  return x ?? 0;
}
function g(): number { return 2; }
";
    let edits = [
        ("return 2", "return 30"),
        ("return 30", "return 3 + 4"),
        ("3 + 4", "3 + 5"),
        (
            "if (x === null) return 1;",
            "if (x === undefined) return 1;",
        ),
        ("3 + 5", "2 + 5"),
        ("x ?? 0", "x ?? 9"),
    ];
    assert_eq!(taken(src, &edits), [true, false, true, false, true, true]);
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

/// A static method is one more definition in each class that inherits it: all get the new value.
#[test]
fn a_literal_in_an_inherited_static_method_is_a_literal_edit() {
    let src = "class A {
  static kind(): string { return \"A\"; }
  static hello(): string { return \"hello \" + this.kind(); }
}
class B extends A {
  static kind(): string { return \"B\"; }
}
class C extends B {}
function main() { console.log(A.hello(), B.hello(), C.hello()); }
";
    let edits = [
        ("\"hello \"", "\"HELLO \""),
        ("\"B\"", "\"b\""),
        ("\"HELLO \"", "\"hello \""),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
}

/// A program whose `@gpu` function calls one function by its name and one a constant holds.
const SHADED: &str = "import { gpu, gpuCode, index } from \"velt/gpu\";
const plus = (x: f32): f32 => less(x) + 1.25;
function less(x: f32): f32 { return x - 0.25; }
function twice(x: f32): f32 { return x * 1.5; }
@gpu
function shade(xs: f32[], @index i: u32): void { xs[i] = twice(plus(xs[i])) + 2.5; }
function title(): string { return \"dawn\"; }
function code(): string { return JSON.stringify(gpuCode(shade)); }
function main() { console.log(title(), 10, code()); }
";

/// `gpuCode` gives a text made of the bodies of a `@gpu` function and of those it calls: a literal
/// edited in one of these is in that text too. Each edit has the same length, so that nothing
/// after it moves.
#[test]
fn a_literal_in_a_gpu_function_is_no_literal_edit() {
    let edits = [("+ 2.5", "+ 7.5"), ("+ 7.5", "+ 2.5")];
    assert_eq!(taken(SHADED, &edits), vec![false; edits.len()]);
}

#[test]
fn a_literal_in_what_a_gpu_function_calls_is_no_literal_edit() {
    for (from, to) in [("* 1.5", "* 3.5"), ("- 0.25", "- 0.75")] {
        assert_eq!(taken(SHADED, &[(from, to), (to, from)]), [false; 2], "{to}");
    }
}

/// The rest of such a program is as any other: an edit there is one of literals alone, also after
/// one in the `@gpu` function.
#[test]
fn a_literal_beside_gpu_code_is_a_literal_edit() {
    let edits = [
        ("\"dawn\"", "\"dusk\""),
        ("+ 2.5", "+ 7.5"),
        ("\"dusk\"", "\"noon\""),
        ("), 10,", "), 2000,"),
    ];
    assert_eq!(taken(SHADED, &edits), [true, false, true, true]);
}
