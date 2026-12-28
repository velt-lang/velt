//! What a check marks by its place in a body, for the lowering to know what can throw there: the reads
//! a test before them says the value of (`hir::Program::tested_reads`), and what throws though the body
//! doesn't show it (`throwing_ops`).

use super::differential::{edit, reloads, Reload};

/// The read stands where it stood and is of the same value, but the test before it is of another now:
/// it may be refused, which the caller's `catch` takes.
#[test]
fn a_read_whose_test_an_edit_takes_away_may_throw() {
    for read in ["return x;", "return x as number;"] {
        let src = format!(
            "function read(x: any, y: any): number {{
  if (typeof x === \"number\") {{ {read} }}
  return 0;
}}
function main() {{
  try {{ console.log(read(1, 2), read(\"a\", 2)); }} catch {{ console.log(\"caught\"); }}
}}
"
        );
        // (Each version the reload takes is compared with the cold one.)
        edit(&src, "typeof x ", "typeof y ");
    }
}

/// A literal that got longer moves what is after it in the body: the marks move with it.
#[test]
fn a_longer_literal_moves_what_a_check_marked() {
    for read in [
        "if (typeof x === \"number\") { return x; } return s.length;",
        "try { return x as number; } catch { return s.length; }",
        "try { return n!; } catch { return s.length; }",
    ] {
        let src = format!(
            "function read(x: any, n: number | null): number {{ const s = \"a\"; {read} }}
function main() {{ console.log(read(1, null), read(\"b\", 2)); }}
"
        );
        let longer = src.replacen("\"a\"", "\"longer\"", 1);
        let out = reloads(&src, &[longer, src.clone()]);
        assert!(
            out.iter().all(|r| matches!(r, Reload::Warm)),
            "{read}: {out:?}"
        );
    }
}
