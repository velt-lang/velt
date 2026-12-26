//! A round that finds types that may be frozen (`crate::freezable`) notes too what only the passes
//! after the bodies' check reached (`lazy_std::too_late`): the check goes on from both in one more
//! round, not in one each. The process-wide round counter (`velt_sema::check_rounds`) counts the
//! rounds of one program: this file has one test.

mod common;

use common::programs::ok_src;

#[test]
fn std_reached_late_takes_no_round_of_its_own_beside_frozen_types() {
    let src = r#"
function main(): void {
  const x: any = 5;
  const o = x as { a: number; f: (n: number) => string };
  console.log(o.a);
  const theme = { dark: false };
  Object.freeze(theme);
  try { theme.dark = true; } catch (e) { console.log(e instanceof TypeError); }
}
"#;
    let before = velt_sema::check_rounds();
    ok_src(src);
    // 3 with a round for each.
    assert_eq!(velt_sema::check_rounds() - before, 2);
}
