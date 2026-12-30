//! Comments and blank lines between top-level definitions change no code: the save is warm, and what is
//! below them has its new lines.

use super::differential::{refused, reloads, Differential, Reload};

/// Definitions of each kind, with code below each whose places a panic and a line table name.
const SRC: &str = r#"import { join } from "velt/path";

const GAP = 18;
const SIZES: number[] = [1, 2, 3];
interface Shape {
  area(): number;
}
class Square implements Shape {
  side: number = 2;
  constructor(n: number) { this.side = n; }
  area(): number { return this.side * GAP; }
}
function at(xs: number[], i: number): number {
  if (i > 9) { throw new RangeError(`no ${i}`); }
  return xs[i];
}
const twice = (n: number): number => n * 2;
async function main() {
  await null;
  console.log(join("a", "b"), new Square(3).area(), at(SIZES, 1), twice(GAP));
}
"#;

fn put(before: &str, comment: &str) -> String {
    assert!(SRC.contains(before), "{before}");
    SRC.replacen(before, &format!("{comment}{before}"), 1)
}

/// Each of `edits` from the version before, warm, and the program a cold build makes of the text as written,
/// without room: the places people see are those of their file.
fn all_warm(edits: &[String]) {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    d.roomless = true;
    for edit in edits {
        let out = d.reload(&[("main.velt", edit)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {edit}");
    }
}

/// Above each kind of definition, at the top and at the end; each from the version before, and undone.
#[test]
fn a_comment_above_a_definition_is_warm_and_moves_the_lines_below() {
    let mut edits: Vec<String> = [
        "import",
        "const GAP",
        "const SIZES",
        "interface",
        "class",
        "function at",
        "const twice",
        "async function main",
    ]
    .iter()
    .map(|d| put(d, "// A comment.\n\n"))
    .collect();
    edits.push(format!("{SRC}// The end.\n"));
    edits.push(SRC.to_string());
    all_warm(&edits);
}

/// A block comment of several lines, one on the definition's own line, blank lines alone, and a comment
/// that goes as another comes.
#[test]
fn comments_of_all_shapes_are_warm() {
    let edits = [
        put("function at", "/* One,\n   two: `é` \"x\" ${y}\n*/\n"),
        put("function at", "/** Doc. */ "),
        put("class", "\n\n\n"),
        put("const twice", "// '\n").replacen("class", "// </div>\nclass", 1),
        // Beside an edit of a body below it, and of one above.
        put("function at", "// It\n").replacen("i > 9", "i > 7", 1),
        put("async function main", "// It\n").replacen("n * 2", "n * 3", 1),
        SRC.to_string(),
    ];
    all_warm(&edits);
}

/// One longer than the room above a definition moves what follows it; the version after has new room.
#[test]
fn a_comment_that_outgrows_its_room_takes_the_cold_front_end_once() {
    let long = format!("// {}\n", "long ".repeat(120));
    let out = reloads(
        SRC,
        &[
            put("class", &long),
            put("class", &format!("{long}// more\n")),
        ],
    );
    refused(&out, "change `main`");
    assert!(matches!(out[1], Reload::Warm), "{out:?}");
}

/// A comment that says where the file's elements come from, and one inside a type, are still another change.
#[test]
fn a_comment_that_may_mean_something_is_cold() {
    let out = reloads(
        SRC,
        &[SRC.replacen("  area(): number;", "  // It.\n  area(): number;", 1)],
    );
    refused(&out, "`#");
}

/// A warning in the code below a comment names its line as it is now (`Differential` compares what is said
/// with a cold build's).
#[test]
fn a_warning_below_a_comment_has_its_new_line() {
    let src = "function f(x?: number): number {
  if (x === null) return 1;
  return x ?? 0;
}
function main() { console.log(f()); }
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    d.roomless = true;
    for edit in [format!("// One.\n// Two.\n{src}"), src.to_string()] {
        let out = d.reload(&[("main.velt", &edit)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {edit}");
    }
}

/// The comment that says why unsafe code is safe is one of its rules: without it the save is the cold front
/// end's, which reports it; another comment beside it is warm.
#[test]
fn a_safety_comment_taken_out_is_cold() {
    let main = "import { one } from \"kit\";\nfunction main() { console.log(one()); }\n";
    let kit = "// SAFETY: for any number.
unsafe function raw(n: number): number { return n; }
export function one(): number {
  // SAFETY: nothing here needs any.
  return unsafe { raw(1) };
}
";
    let package = "import type { Package } from \"velt/package\";\nexport const pkg: Package = ";
    let app = format!(
        "{package}{{ name: \"app\", version: \"0.1.0\", dependencies: {{ kit: {{ path: \"../kit\" }} }}, allowNative: [\"kit\"] }};\n"
    );
    let native =
        format!("{package}{{ name: \"kit\", version: \"0.1.0\", native: {{ c: {{}} }} }};\n");
    let files = [
        ("app/main.velt", main),
        ("app/package.velt", &app),
        ("kit/package.velt", &native),
        ("kit/src/lib.velt", kit),
    ];
    let mut d = Differential::start_at(&files, "app/main.velt").expect("the program builds");
    let out = d.reload(&[("kit/src/lib.velt", &format!("// The kit.\n{kit}"))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let without = kit.replacen("// SAFETY: for any number.\n", "", 1);
    let out = d.reload(&[("kit/src/lib.velt", &without)]);
    refused(&[out], "unsafe code");
}
