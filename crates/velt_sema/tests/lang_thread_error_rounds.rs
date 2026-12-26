//! An error about what crosses to another thread, in a program with proxies whose traps throw: the
//! errors of calls through `any` are turned off first, and those of proxies stay on (`rounds.rs`,
//! `AnyFirst`). The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one
//! program: this file has one test.

mod common;

use common::programs::{load_file, repo_root};

#[test]
fn a_thread_error_starts_over_without_the_calls_through_any_first() {
    let file = repo_root().join("tests/golden/lang/thread_error_keeps_traps.velt");
    let before = velt_sema::check_rounds();
    let loaded = load_file(&file);
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
    // 17 when the errors of proxies are turned off first, in three steps.
    let rounds = velt_sema::check_rounds() - before;
    assert!(rounds <= 11, "{rounds} rounds");
}
