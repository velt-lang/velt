//! What the pull request's benchmark check depends on ([`crate::plan::Plan::bench`]): a change
//! to these runs the `pr-bench` job in .github/workflows/ci.yml, which counts the instructions
//! of the nightly's benchmarks (bench/nightly.sh) built by the merge base and by the head, and
//! fails on a benchmark more than 3% over the base, the review rule (#5337). Until it, only the
//! nightly counted them, a day after the change and mixed with others. Other changes don't
//! change the programs' code, and don't pay for the job's two release builds and two runs.

const PATHS: &[&str] = &[
    // What decides a program's code: the checker's decisions (views, specializations), lowering,
    // the optimizer and the release code generator.
    "crates/velt_sema/src/",
    "crates/velt_vir/src/",
    "crates/velt_opt/src/",
    "crates/velt_codegen_llvm/src/",
    // Which std function a construct calls (the hook table), and veltc's driver of the release
    // build: the optimizer's level and the choice of code generator.
    "crates/velt_common/src/std_hooks.rs",
    "crates/velt_common/src/std_hooks/",
    "crates/veltc/src/driver/optimize.rs",
    "crates/veltc/src/backend.rs",
    // How std is compiled into a program and what of it may be inlined, and the link.
    "crates/veltc/src/driver/std_cache/",
    "crates/veltc/src/link.rs",
    // std is compiled into every program, and its runtime support with it.
    "std/",
    "crates/velt_support/src/",
    // The benchmarks' script and the gate.
    "bench/nightly.sh",
    "crates/xtask/src/bench_gate.rs",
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
    fn the_compiler_std_and_the_script_run_it() {
        assert!(depends_on("crates/velt_sema/src/check/mod.rs"));
        assert!(depends_on("crates/velt_vir/src/lower/transfer.rs"));
        assert!(depends_on("crates/velt_opt/src/lib.rs"));
        assert!(depends_on("crates/velt_codegen_llvm/src/lib.rs"));
        assert!(depends_on("crates/velt_support/src/lib.rs"));
        assert!(depends_on("crates/velt_common/src/std_hooks.rs"));
        assert!(depends_on(
            "crates/velt_common/src/std_hooks/promise_hooks.rs"
        ));
        assert!(depends_on("crates/veltc/src/driver/optimize.rs"));
        assert!(depends_on("crates/veltc/src/backend.rs"));
        assert!(depends_on("crates/veltc/src/driver/std_cache/no_inline.rs"));
        assert!(depends_on("crates/veltc/src/link.rs"));
        assert!(depends_on("std/lang/hooks/sched.velt"));
        assert!(depends_on("bench/nightly.sh"));
        assert!(depends_on("crates/xtask/src/bench_gate.rs"));
    }

    #[test]
    fn tests_docs_the_debug_backend_and_the_front_end_do_not() {
        assert!(!depends_on("crates/velt_vir/tests/goldens.rs"));
        assert!(!depends_on("crates/velt_codegen_cl/src/lib.rs"));
        assert!(!depends_on("crates/velt_syntax/src/lexer.rs"));
        assert!(!depends_on("crates/veltc/src/main.rs"));
        assert!(!depends_on("tests/golden/lang/lock_walk_cycles.velt"));
        assert!(!depends_on("bench/hot_loop.velt"));
        assert!(!depends_on("docs/internals/maintaining.md"));
    }
}
