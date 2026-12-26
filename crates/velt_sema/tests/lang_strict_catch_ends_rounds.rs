//! A program with an error that nothing a check gives up mends, a `catch` read as written and calls
//! through `any` that may throw: the check ends (#7476). It started over with the strict rule for
//! `catch`es from the start each time all else was given up. The process-wide round counter
//! (`velt_sema::check_rounds`) counts the rounds of one program: this file has one test.

mod common;

use common::programs::err_src;

/// `later()` is neither awaited nor spawned.
const PROGRAM: &str = r#"
class Bad extends Error {
  code = 7;
}
function save(v: unknown): string {
  return JSON.stringify(v);
}
const method = {
  toJSON(): string {
    throw new Bad("m");
  },
};
async function later(): Promise<number> {
  return 1;
}
function show(): void {
  later();
  try {
    console.log(save(method));
  } catch (e) {
    console.log(e instanceof Bad ? e.code : "other");
  }
}
show();
"#;

#[test]
fn a_check_that_gave_everything_up_ends() {
    let before = velt_sema::check_rounds();
    let errors = err_src(PROGRAM);
    assert!(errors.contains("floating promise"), "{errors}");
    // 15 when all is given up step by step a second time.
    let rounds = velt_sema::check_rounds() - before;
    assert!(rounds <= 11, "{rounds} rounds");
}
