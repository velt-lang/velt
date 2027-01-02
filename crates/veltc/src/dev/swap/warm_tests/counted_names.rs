//! What the running version counts is handed on by name, to a cold build too, whose check may know no such type.

use super::{Differential, Reload};

/// A list of functions that is counted for a closure pushed into it. Without the closure the check has another type
/// for the list, and lowering alone makes the one that is counted: a cold build counted it no more, where the
/// warm one did, and the program restarted for it.
#[test]
fn a_type_that_lowering_alone_makes_stays_counted() {
    let program = |before: &str, push: &str, next: &str, read: &str| {
        format!(
            "function checked(v: number): number[] {{
  if (v > 90) throw new Error(`${{v}} is too much`);
  return [v, v + 1];
}}
{before}{next}const run: (() => string)[] = [];
function put(): string {{
  {push}return run.length === 0 ? \"none\" : run[0]();
}}
function main() {{ console.log(checked(1).length, put(){read}); }}
"
        )
    };
    let first = program(
        "const before = { v: checked(4) };\n",
        "if (run.length === 0) run.push(() => \"c\" + before.v.join(\"-\"));\n  ",
        "",
        "",
    );
    let second = program("", "", "", "");
    let third = program("", "", "const next = { v: checked(70) };\n", ", next.v");
    let mut d = Differential::start(&[("main.velt", &first)]).expect("the program builds");
    for text in [&second, &third] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {text}");
    }
}
