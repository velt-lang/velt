//! What the pull request's yardstick check depends on ([`crate::plan::Plan::yardstick`]): a
//! change to these runs the `pr-yardstick` job in .github/workflows/ci.yml, which measures
//! `velt check` and a debug build of the 10k-line program under callgrind at the merge base and
//! at the head (bench/compile/scale/yard_gate.py). The nightly's yardstick alone let two pull
//! requests grow debug lowering by 3-9% before anything measured them (#5278, #5337). Other
//! changes don't pay for the job's two release builds: the code generator and the driver are
//! measured by the nightly.

const PATHS: &[&str] = &[
    // The front end, the checker, lowering and the optimizer: what a debug build and a check
    // spend their instructions in.
    "crates/velt_syntax/src/",
    "crates/velt_sema/src/",
    "crates/velt_vir/src/",
    "crates/velt_opt/src/",
    // std is checked and lowered with every program.
    "std/",
    // The yardstick and the gate.
    "bench/compile/scale/",
    "crates/xtask/src/yardstick_gate.rs",
];

/// Whether the check depends on `path`.
pub fn depends_on(path: &str) -> bool {
    PATHS
        .iter()
        .any(|p| path == *p || (p.ends_with('/') && path.starts_with(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiler_std_and_the_yardstick_run_it() {
        assert!(depends_on("crates/velt_vir/src/lower/transfer.rs"));
        assert!(depends_on("crates/velt_sema/src/check/mod.rs"));
        assert!(depends_on("crates/velt_syntax/src/lexer.rs"));
        assert!(depends_on("crates/velt_opt/src/lib.rs"));
        assert!(depends_on("std/lang/hooks/sched.velt"));
        assert!(depends_on("bench/compile/scale/yard_gate.py"));
        assert!(depends_on("crates/xtask/src/yardstick_gate.rs"));
    }

    #[test]
    fn tests_docs_and_other_crates_do_not() {
        assert!(!depends_on("crates/velt_vir/tests/goldens.rs"));
        assert!(!depends_on("crates/velt_sema/Cargo.toml"));
        assert!(!depends_on("crates/velt_codegen_cl/src/lib.rs"));
        assert!(!depends_on("crates/veltc/src/main.rs"));
        assert!(!depends_on("tests/golden/lang/lock_walk_cycles.velt"));
        assert!(!depends_on("docs/internals/design/cycles.md"));
        assert!(!depends_on("bench/compile/scaled.py"));
    }
}
