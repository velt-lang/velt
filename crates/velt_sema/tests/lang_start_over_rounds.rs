//! A check that is sure to start over does so at once (`rounds::starts_over`): what the ladder's later
//! steps would each check the program again for, here a type that may be frozen, is noted for the
//! check that follows. The process-wide round counter (`velt_sema::check_rounds`) counts the rounds
//! of one program: this file has one test.

mod common;

use common::programs::ok_src;

/// `all` may not throw, which only the strict rule for `val`'s `catch` keeps: a start-over.
const PROGRAM: &str = r#"
interface Theme { name: string; dark: boolean }
function lock(t: Theme): Theme { return Object.freeze(t); }
function paint(t: Theme): void { t.dark = !t.dark; }

const o: any = { f: () => { throw new RangeError("any"); } };
function soft() {
  try { o.f(); } catch (e) { return "caught " + String(e); }
  return "-";
}
function val(data: any) {
  try {
    return data.items.length as number;
  } catch (e) {
    const fail = () => { throw e; };
    fail();
    return 0;
  }
}
function all(): number throws never { return val({ items: [1, 2, 3] }); }

const theme: Theme = { name: "t", dark: false };
paint(theme);
console.log(lock(theme).dark, soft(), all());
"#;

#[test]
fn a_check_that_starts_over_takes_what_it_found_with_it() {
    let before = velt_sema::check_rounds();
    ok_src(PROGRAM);
    // 3 when the program is first checked again with the frozen type.
    assert_eq!(velt_sema::check_rounds() - before, 2);
}
