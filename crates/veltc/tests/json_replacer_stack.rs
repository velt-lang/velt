//! The stack a JSON replacer's walk takes per level (std/encoding/json/any_replace.velt): a
//! replacer returning a new value at every level must reach `JSON_CALLBACK_DEPTH`'s `RangeError`
//! before the thread's stack runs out, as tests/golden/std/json_replacer_nested_calls.velt's
//! "endless" case does. Its recursive functions keep what they would inline out of line
//! (`memberOf`, `nextRead`, `jsonReplaced`'s `@noInline`); inlined, a level took about 10% more
//! and the golden overflowed Windows' stack in `--release`. Linux: the golden, built
//! `--release`, runs within a stack of `BUDGET_KB` (it needs about 7,200 KB; 7,800 with the
//! inlining).
//!
//! And the walks' stack check (std/lang/hooks/stack.velt, #4040): with a stack far smaller than
//! the depth count needs, tests/golden/std/json_walk_stack.velt still prints its `.out`, each
//! walk cut by a catchable `RangeError` where the stack the thread was given (its `RLIMIT_STACK`)
//! is nearly out, not by a crash.

#![cfg(target_os = "linux")]

mod no_window;
mod test_dir;

/// The stack the golden may take, in KB: a margin of about 4% over what it needs.
const BUDGET_KB: u32 = 7500;

/// The stack `json_walk_stack` runs in, in KB: about a quarter of what its deepest walks need.
const SMALL_KB: u32 = 2048;

#[test]
fn a_replacers_endless_walk_fits_its_stack_budget() {
    run_within("json_replacer_nested_calls", BUDGET_KB);
}

#[test]
fn deep_walks_stop_where_a_small_stack_ends() {
    run_within("json_walk_stack", SMALL_KB);
}

/// Builds golden `name` (tests/golden/std) `--release` and runs it with a stack of `kb` KB: it
/// must print its `.out` and exit 0.
fn run_within(name: &str, kb: u32) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let golden = root.join("tests/golden/std").join(name);
    let dir = test_dir::TestDir::new();
    let exe = dir.path().join("walk");
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "-o"])
        .arg(&exe)
        .arg(golden.with_extension("velt"))
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "velt build --release: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The soft limit of the stack, lowered for the program alone.
    let run = no_window::command("sh")
        .arg("-c")
        .arg(format!("ulimit -s {kb} && exec \"$0\""))
        .arg(&exe)
        .output()
        .unwrap();
    let want = std::fs::read_to_string(golden.with_extension("out")).unwrap();
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout) == want,
        "{name} needs more than {kb} KB of stack ({:?}): {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
}
