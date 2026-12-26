//! A round that is repeated, for the types it finds may be frozen or for the views of objects it
//! finds, ends without the checks that only report (`object_copies::repeated`, #7066).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// A program that freezes an object of a type whose field it writes, with `after` in it.
fn freezes(after: &str) -> String {
    format!(
        "interface Point {{ x: number; y: number }}\n\
         function move(p: Point): void {{\n  p.x = p.x + 1;\n}}\n\
         function main() {{\n  const p: Point = Object.freeze({{ x: 1, y: 2 }});\n  \
         try {{\n    move(p);\n  }} catch (e) {{\n    console.log(\"frozen\");\n  }}\n{after}}}\n"
    )
}

#[test]
fn a_repeated_round_ends_without_the_checks_that_only_report() {
    let ended = || [check_work().ended_rounds];
    let _serial = serial();
    let rounds = |src: &str| counted_work(&load_src(src), &ended)[0];
    assert_eq!(rounds(&freezes("")), 1, "the round that finds `Point`");
    assert_eq!(rounds("function main() { console.log(1); }"), 0);
    let views = "interface Row { id: number; name: string }\n\
                 function rename(x: any): void {\n  const r = x as Row;\n  r.name = \"b\";\n}\n\
                 function main() {\n  const row = { id: 1, name: \"a\", extra: true };\n  \
                 rename(row);\n  console.log(row.name);\n}\n";
    assert_eq!(rounds(views), 1, "the round that finds `row` a view");
    // An error of the last round's own is still told.
    let loaded = load_src(&freezes(
        "  let n = 0;\n  spawn(async () => {\n    n = 1;\n  });\n  console.log(n);\n",
    ));
    let (program, _) = loaded.check();
    assert!(program.is_none(), "the write of `n` on another thread");
}
