//! What a test does when a tool it needs is not installed: it fails and says what is missing.
//! libtest reports a test that returns early as `ok` and hides what it printed, so a skip only
//! noted there reads as a pass.
//!
//! With `VELT_MISSING_TOOLS=skip`, or `CI` set, the test is skipped instead, with a line on the
//! terminal. A CI job whose tools must be there has a variable of its own for that
//! (`VELT_WASM_PREBUILT`, `VELT_WORKERD`, ...).

use std::io::Write;

/// Fails the running test for want of `missing`, or says on the terminal that it is skipped.
pub fn missing_tool(missing: &str) {
    let var = |name| std::env::var(name).unwrap_or_default();
    assert!(
        skips(&var("VELT_MISSING_TOOLS"), &var("CI")),
        "{missing} is not available: install it, or set VELT_MISSING_TOOLS=skip"
    );
    let thread = std::thread::current();
    // Not `eprintln!`, which libtest captures.
    let _ = writeln!(
        std::io::stderr(),
        "test {} ... ignored, NOT RUN: {missing} is not available",
        thread.name().unwrap_or("?")
    );
}

/// Whether a test without its tool is skipped, by `VELT_MISSING_TOOLS` (`skip` or `fail`) and,
/// where that says neither, `CI`.
fn skips(setting: &str, ci: &str) -> bool {
    match setting {
        "skip" => true,
        "fail" => false,
        _ => !ci.is_empty(),
    }
}

#[test]
fn a_missing_tool_fails_unless_skipping_is_asked_for() {
    assert!(!skips("", ""));
    assert!(skips("skip", ""));
    assert!(skips("", "true"));
    assert!(!skips("fail", "true"));
}
