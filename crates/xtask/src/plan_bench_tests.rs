//! Which changes run the pull request's benchmark check (`pr-bench`).

use super::*;

#[test]
fn the_benchmark_check_runs_for_what_decides_a_programs_code() {
    for path in [
        "crates/velt_sema/src/lib.rs",
        "crates/velt_vir/src/lower/transfer.rs",
        "crates/velt_opt/src/lib.rs",
        "crates/velt_codegen_llvm/src/lib.rs",
        "std/lang/hooks/sched.velt",
        "bench/nightly.sh",
    ] {
        assert!(plan(&[path]).bench, "{path}");
    }
    for path in [
        "crates/velt_syntax/src/lib.rs",
        "crates/velt_codegen_cl/src/lib.rs",
        "crates/velt_vir/tests/goldens.rs",
        "tests/golden/lang/lock_walk_cycles.velt",
        ".github/workflows/ci.yml",
    ] {
        assert!(!plan(&[path]).bench, "{path}");
    }
    // A full run has no base to count against: the nightly counts.
    assert!(!Plan::everything("--full").bench);
    assert!(plan(&["Cargo.lock", "crates/velt_opt/src/lib.rs"]).bench);
}
