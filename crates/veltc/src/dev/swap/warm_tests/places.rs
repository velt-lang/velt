//! Saves that move code within the edited body: what the check keeps by its place there stays where it was
//! (velt_loader `edit_room.rs`), so none of them goes the cold way.

use super::differential::{Differential, Reload};

/// Each of `edits` of `src` reloads warm, to the program a cold build makes with the kept build's blanks, and to
/// the one it makes of the text as written, its lines, columns and messages too.
fn all_warm(src: &str, edits: &[String]) {
    for roomless in [false, true] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        d.roomless = roomless;
        for edit in edits {
            let out = d.reload(&[("main.velt", edit)]);
            assert!(matches!(out, Reload::Warm), "{out:?}: {edit}");
        }
    }
}

/// Code the check keeps by its place: a key that is a name, a nested function, and an arrow that calls itself.
const KEPT: [&str; 4] = [
    "for (let i = 0; i < 2; i++) all[i] = i + 1;",
    "const o: Record<string, number> = { [KEY]: 1 };\n  all[1] = o[KEY];",
    "function twice(n: number): number { return n * 2; }\n  all[1] = twice(2);",
    "const down = (n: number): number => (n < 1 ? 1 : down(n - 1));\n  all[1] = down(3);",
];

fn source(kept: &str) -> String {
    format!(
        "const KEY = \"k\";
function fill(at: number): number[] {{
  console.log(\"before it\", at + 10);
  const all: number[] = [0, 0];
  {kept}
  console.log(\"after it\", at + 20);
  return all;
}}
export const App = (() => ({{
  say: () => {{
    const all: number[] = [0, 0];
    console.log(\"in the app\");
    {kept}
    return all.join();
  }},
}}))();
console.log(fill(1).join(), App.say());
"
    )
}

#[test]
fn code_kept_by_its_place_stays_there() {
    for kept in KEPT {
        let src = source(kept);
        let edits: Vec<String> = [
            ("before it", "well before it"),
            ("before it", "well before it, and more"),
            ("before it", "b"),
            ("before it\"", "before\\u{e9}\u{e9}\u{4e2d}\u{1f600} it\""),
            ("\"before it\", at", "\"before it\",\n    at"),
            ("at + 10", "at - 10000 * at"),
            ("after it", "a long time after it"),
            ("in the app", "in the app itself"),
            ("in the app\");", "in the app\"); // said"),
            ("in the app", "app"),
        ]
        .iter()
        .map(|(from, to)| {
            assert!(src.contains(from), "{from}");
            src.replacen(from, to, 1)
        })
        .chain([src.clone()])
        .collect();
        all_warm(&src, &edits);
    }
}

/// A statement more, one less, and one that needs more than the blanks before the next line: what comes after
/// stays, from the next line or one after it.
#[test]
fn statements_come_and_go_before_code_kept_by_its_place() {
    let src = source(KEPT[0]);
    let first = "console.log(\"before it\", at + 10);\n";
    let edits = [
        src.replacen(first, &format!("{first}  console.log(\"one more\");\n"), 1),
        src.replacen(&format!("  {first}"), "", 1),
        src.replacen("before it", &"far ".repeat(12), 1),
        src.clone(),
    ];
    all_warm(&src, &edits);
}

/// An edit that needs more than the blanks before what is kept by its place is checked cold, once: that makes new
/// blanks.
#[test]
fn an_edit_longer_than_the_blanks_is_cold_once() {
    let src = source(KEPT[0]);
    let mut d = Differential::start(&[("main.velt", &src)]).expect("the program builds");
    let long = |n: usize| src.replacen("before it", &"far ".repeat(n), 1);
    let out = d.reload(&[("main.velt", &long(50))]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
    for n in [55, 60, 40] {
        let out = d.reload(&[("main.velt", &long(n))]);
        assert!(matches!(out, Reload::Warm), "{n}: {out:?}");
    }
}

/// A whole page is one constant, and one statement in it: its lines have blanks of their own.
#[test]
fn the_lines_of_one_long_expression_stay() {
    let src = "const KEY = \"k\";
const wrap = (of: () => string[]): (() => string[]) => of;
export const Page = wrap(() => [
  \"a title\",
  \"a text\".toUpperCase(),
  [1, 2]
    .map((n) => ((o: Record<string, number>) => o[KEY])({ [KEY]: n }))
    .join(),
  JSON.stringify({
    label: \"a label\",
    size: 10,
  }),
  ((all: number[]) => {
    for (let i = 0; i < 2; i++) all[i] = i;
    return all.join();
  })([5, 6]),
]);
console.log(Page().join());
";
    let edits: Vec<String> = [
        ("a title", "a longer title"),
        ("a title", "\u{4e2d}\u{1f600}"),
        ("a text", "t"),
        ("[1, 2]", "[1, 2000]"),
        ("a label", "a label of some length"),
        ("size: 10,", "size: 1,"),
        ("  \"a title\",\n", ""),
        ("  \"a title\",\n", "  \"a title\",\n  \"and another\",\n"),
    ]
    .iter()
    .map(|(from, to)| {
        assert!(src.contains(from), "{from}");
        src.replacen(from, to, 1)
    })
    .chain([src.to_string()])
    .collect();
    all_warm(src, &edits);
}

/// An edit in an arrow that calls itself leaves its end where it was.
#[test]
fn an_arrow_that_calls_itself_ends_where_it_did() {
    let src = "function deep(n: number): number[] {
  const all: number[] = [];
  const add = (of: number, by: number): void => {
    if (of > 0) {
      add(of - 1, by + 1);
      all.push(by);
    }
  };
  add(n, 0);
  return all;
}
console.log(deep(3).join());
";
    let edits = [
        src.replacen("by + 1", "by + 1000", 1),
        src.replacen("by + 1", "by * 2 + 1", 1),
        src.replacen("push(by)", "push(by, 7)", 1),
        src.to_string(),
    ];
    all_warm(src, &edits);
}
