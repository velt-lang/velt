//! The plans of real changes whose breakage reached a merge train (2026-12-07), from the files each
//! pull request touched (`plan_cases/pr<n>.txt`) and the workspace's real dependency graph. None
//! of these pull requests had run `ci` before its train: these tests pin that the selection,
//! had it run, would have run what failed there.

use super::*;
use crate::graph::Graph;

fn repo_plan(files: &str) -> Plan {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let graph = Graph::load(&root).expect("the workspace's crates");
    let paths: Vec<String> = files.lines().map(String::from).collect();
    Plan::for_paths(&graph, &paths)
}

/// What every one of them must run: each test of the workspace, and every golden (lang/
/// included) in debug and release mode.
fn runs_every_test_and_golden(plan: &Plan) {
    assert!(plan.all_tests, "{}", plan.describe());
    assert_eq!(plan.veltc, Veltc::All);
    assert_eq!(plan.goldens, Goldens::All);
    assert_eq!(plan.golden_env(), None);
    let tests = plan.filterset().expect("tests run");
    assert!(tests.starts_with("all() - "), "{tests}");
}

/// #4548 (console.log formats a non-literal first argument: sema, velt_common, std console
/// hooks) broke lang/any_literal_setter, lang/intersection_infer_first, lang/narrow_cleared_reads
/// and an ICE in VIR verification in its trains.
#[test]
fn a_sema_and_std_console_change_runs_every_lang_golden() {
    let plan = repo_plan(include_str!("plan_cases/pr4548.txt"));
    runs_every_test_and_golden(&plan);
    assert!(!plan.full);
    // A sema change is a pipeline change; the std change alone selects the same.
    let std_only = repo_plan("std/lang/hooks/console_format_value.velt");
    runs_every_test_and_golden(&std_only);
    let sema_only = repo_plan("crates/velt_sema/src/body/switch/select.rs");
    assert_eq!(sema_only.goldens, Goldens::All);
    assert_eq!(sema_only.veltc, Veltc::All);
}

/// #4242 and #4358 (std's string core, velt_rt deletions, the rt_abi*.md tables) broke the test of
/// the documented runtime ABI (now velt_common's `documented_abi`) in their trains.
#[test]
fn a_runtime_abi_change_runs_the_documented_abi_test() {
    for files in [
        include_str!("plan_cases/pr4242.txt"),
        include_str!("plan_cases/pr4358.txt"),
    ] {
        let plan = repo_plan(files);
        runs_every_test_and_golden(&plan);
        // (`--full` lists no packages: its filterset is every test.)
        assert!(plan.full || plan.packages.contains("velt_common"));
    }
    // Each of the contract's tables alone.
    for path in [
        "docs/internals/contracts/rt_abi.md",
        "docs/internals/contracts/rt_abi_async.md",
    ] {
        let plan = repo_plan(path);
        let tests = plan.filterset().expect("tests run");
        assert!(
            plan.all_tests || tests.contains("package(velt_common)"),
            "{path}: {tests}"
        );
    }
    // The rest of the internals docs is read by no test.
    assert!(!repo_plan("docs/internals/README.md").needs_build());
}

/// #4589 (only crates/veltc/tests/std_scheduler_carry.rs) failed on Windows in its train: the
/// queue checks Windows for it, and `repeat` runs the file under load (`repeat_tests.rs`), which
/// the pull request's Windows job does too (`repeat_rust` in its plan).
#[test]
fn a_changed_veltc_test_file_is_checked_on_windows() {
    let plan = repo_plan(include_str!("plan_cases/pr4589.txt"));
    assert_eq!(plan.veltc, Veltc::All);
    assert!(plan.other_os.is_some(), "{}", plan.describe());
    assert!(crate::repeat_rust::is_rust_test(
        "crates/veltc/tests/std_scheduler_carry.rs"
    ));
}

/// #5381 added crates/veltc/tests/startup_order.rs, which names packages/http-server without
/// being in `package_users::USERS` (added since, so its file list here is without that): the
/// test that says so is xtask's, no crate the change touched, and stopped a train of ten. The
/// tests that compare the repository's files with lists run whatever is tested.
#[test]
fn any_tested_change_runs_the_tests_of_the_repository_s_lists() {
    for files in [
        include_str!("plan_cases/pr5381.txt"),
        "crates/veltc/tests/startup_order.rs",
        "crates/velt_common/src/lib.rs",
        "crates/velt_lsp/src/hover.rs",
        "packages/http-server/src/lib.velt",
        "tests/golden/lang/foo.velt",
        "examples/apps/chat/package.velt",
        "std/net/index.test.velt",
        "README.md",
    ] {
        let plan = repo_plan(files);
        let tests = plan.filterset().expect(files);
        assert!(!plan.full && !plan.all_tests, "{files}");
        for repository in ["package(xtask)", "binary_id(veltc::standards)"] {
            assert!(tests.contains(repository), "{files}: {tests}");
        }
    }
    // std selects every test already.
    runs_every_test_and_golden(&repo_plan("std/net/index.velt"));
}
