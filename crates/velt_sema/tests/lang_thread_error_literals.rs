//! What an error about a closure that crosses to another task takes no round of its own for: no type of a
//! literal takes it away. The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one
//! program: this file has one test.

mod common;

use common::programs::err_src;

/// The rounds the check of `src` takes, and what it says.
fn rounds(src: &str) -> (usize, String) {
    let before = velt_sema::check_rounds();
    let said = err_src(src);
    (velt_sema::check_rounds() - before, said)
}

#[test]
fn errors_about_threads_are_tried_with_no_tuple() {
    // The array literal would be a tuple in a check that an error asks for.
    let with = |pair: &str| {
        format!(
            "import {{ channel }} from \"velt/sync\";
class Holder {{ cb: (() => void) | null = null; }}
const pair = {pair};
async function main() {{
  let n = 0;
  const h = new Holder();
  h.cb = (): void => {{ n += 1; }};
  await channel<Holder>().send(h);
  console.log(n, pair.length);
}}
await main();
"
        )
    };
    let (plain, said) = rounds(&with("[1, 3]"));
    assert!(said.contains("another thread"), "{said}");
    let (taken, said) = rounds(&with("[\"z\", 3] as const"));
    assert!(said.contains("another thread"), "{said}");
    assert_eq!(taken, plain, "{said}");
}
