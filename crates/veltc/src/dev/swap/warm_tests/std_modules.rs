//! Edits after which the program needs a module of std that its first check didn't load.

use super::*;

/// Code that calls a function of std by a module the first check had no need of is checked cold,
/// which loads it: the first text given to `console.log` as a format (it was printed with its `%d`),
/// a comparison of a `bigint` with a number.
#[test]
fn an_edit_that_first_needs_a_module_of_std_is_checked_cold() {
    for (body, from, to) in [
        (
            "const t: [number, string] = [7, \"a %d b\"]; console.log(t[0], 5);",
            "t[0]",
            "t[1]",
        ),
        (
            "const s = \"a %d b\" + 1; console.log(s.length, 5);",
            "s.length",
            "s",
        ),
        (
            "const b = BigInt(5); const n = 4; console.log(b > BigInt(4), n);",
            "BigInt(4),",
            "n,",
        ),
    ] {
        let src = format!("function main() {{ {body} }}\n");
        refused(&edit(&src, from, to), "std code");
    }
}
