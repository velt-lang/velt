//! Which changes run the pull request's yardstick check (`pr-yardstick`).

use super::*;

#[test]
fn the_yardstick_check_runs_for_the_front_end_lowering_the_optimizer_and_std() {
    for path in [
        "crates/velt_vir/src/lower/transfer.rs",
        "crates/velt_sema/src/lib.rs",
        "crates/velt_syntax/src/lib.rs",
        "crates/velt_opt/src/lib.rs",
        "std/lang/hooks/sched.velt",
        "bench/compile/scale/yardstick.py",
    ] {
        assert!(plan(&[path]).yardstick, "{path}");
    }
    for path in [
        "crates/velt_codegen_llvm/src/lib.rs",
        "crates/velt_vir/tests/goldens.rs",
        "tests/golden/lang/lock_walk_cycles.velt",
        ".github/workflows/ci.yml",
    ] {
        assert!(!plan(&[path]).yardstick, "{path}");
    }
    // A full run has no base to measure against: the nightly measures.
    assert!(!Plan::everything("--full").yardstick);
    assert!(plan(&["Cargo.lock", "crates/velt_vir/src/lib.rs"]).yardstick);
    assert!(plan(&["crates/velt_vir/src/lib.rs", "Cargo.lock"]).yardstick);
}
