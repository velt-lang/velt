//! The stack a long recursive function takes per level in a release build: the locals of its arms
//! are never alive together, so they share the frame (velt_codegen_llvm `function/lifetimes.rs`,
//! #7474). tests/golden/std/stack_of_long_function.velt has twelve arms with strings of their own
//! and goes 4,000 levels deep.

#![cfg(target_os = "linux")]

mod no_window;
mod test_dir;

/// The stack the golden may take, in KB. Each arm with a place of its own, it takes over 4,096.
const BUDGET_KB: u32 = 2048;

#[test]
fn the_arms_of_a_long_function_share_its_frame() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let golden = root.join("tests/golden/std/stack_of_long_function");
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
        .arg(format!("ulimit -s {BUDGET_KB} && exec \"$0\""))
        .arg(&exe)
        .output()
        .unwrap();
    let want = std::fs::read_to_string(golden.with_extension("out")).unwrap();
    assert!(
        run.status.success() && String::from_utf8_lossy(&run.stdout) == want,
        "the walk needs more than {BUDGET_KB} KB of stack ({:?}): {}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
}
