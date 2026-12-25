//! Edits in programs that read constants of C headers, whose values the driver gives the program
//! after its check.

use super::*;

/// The program of a reload has the constants' values as the cold one has: an edit of a body that
/// reads one, or beside it, is spliced. A header that changed with the edit goes cold.
#[test]
fn an_edit_in_a_program_reading_a_c_constant_reloads_warm() {
    let main = "declare c const SMALL_ONE: i32;
declare c const SMALL_TWO: i32;
declare c(\"small\") function small_twice(n: i32): i32;
function say(n: i32): string {
  return `first ${n}`;
}
function sum(): i32 { return SMALL_ONE + SMALL_TWO; }
function main() {
  // SAFETY: it takes a number and gives one.
  const n = unsafe { small_twice(SMALL_ONE) };
  console.log(say(n), sum());
}
";
    let header = "enum { SMALL_ONE = 1, SMALL_TWO = 2 };\nint small_twice(int n);\n";
    let files = [
        ("main.velt", main),
        (
            "package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"small\",
  version: \"0.1.0\",
  native: { c: { small: { sources: [\"native/small.c\"], headers: [\"native/small.h\"] } } },
};
",
        ),
        ("native/small.h", header),
        (
            "native/small.c",
            "#include \"small.h\"\nint small_twice(int n) { return n * 2; }\n",
        ),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let mut now = main.to_string();
    for (from, to) in [
        ("first ", "the second "),
        ("SMALL_ONE + SMALL_TWO", "SMALL_TWO * 10 + SMALL_ONE"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
        assert_eq!(d.whole, None, "{from}: lowered whole");
    }
    let header = header.replace("SMALL_TWO = 2", "SMALL_TWO = 3");
    let now = now.replace("the second", "the third");
    let out = d.reload(&[("main.velt", &now), ("native/small.h", &header)]);
    refused(&[out], "a C header changed");
}
