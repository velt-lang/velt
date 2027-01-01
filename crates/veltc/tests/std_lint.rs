//! The tests of the programs in scripts/ that are written in Velt (`velt test scripts/…`):
//!
//! - scripts/std-lint's own rules: the `// SAFETY:` rule (scripts/std-lint/safety.velt, #3496),
//!   which `cargo xtask precheck` runs on the std files a change touches. veltc's own check of the
//!   same rule, over std's parsed modules, is `native::unsafe_sites::std_tests`. And the `catch`
//!   rule (scripts/std-lint/catches.velt, #7066).
//! - scripts/promise-errors, which rewrites a program for the types of 0.7 (#7066).

use std::path::Path;

mod no_window;
mod test_dir;

/// Runs the tests of `file`, a path from the repository's root.
fn passes_its_tests(file: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = test_dir::TestDir::new();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["test", "--no-cache", file])
        .current_dir(&root)
        .env("VELT_HOME", home.path().join("home"))
        .output()
        .expect("run velt test");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains(" 0 failed") && !stdout.contains(" 0 passed"),
        "velt test {file}: exit {:?}\n{stdout}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn std_lint_rules_pass_their_tests() {
    passes_its_tests("scripts/std-lint/safety.test.velt");
    passes_its_tests("scripts/std-lint/catches.test.velt");
    passes_its_tests("scripts/std-lint/slots.test.velt");
}

#[test]
fn promise_errors_passes_its_tests() {
    passes_its_tests("scripts/promise-errors/rewrite.test.velt");
}
