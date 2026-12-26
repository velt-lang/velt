//! A pull request's tests and goldens in shards.
//!
//! The tests: a change to a compiler crate or std selects every test of `veltc`, which with the
//! other crates' took 57 to 109 minutes in the one `test` job, after a build of 7 to 14 (24 pull
//! requests, 2026-12-23), and a failure showed only when all of them had run. ci.yml's `pr-tests` runs
//! them as the merge queue does (.github/workflows/queue-tests.yml): one build, then [`TEST_SHARDS`]
//! jobs. The `pr` matrix then has `steps` instead of `test`: what isn't a nextest test (doctests,
//! `velt fmt`, std-lint, ...) and the changed tests repeated under load. A pull request that
//! selects fewer tests keeps the single `test` job.
//!
//! The goldens (#4672): when the plan selects every golden, the goldens,
//! the WebAssembly goldens and the VIR identity no longer fit one job's time limit on a hosted
//! runner (a change to std's hooks ran past 210 minutes, its WebAssembly part alone 6,443 s), so
//! ci.yml's `pr-golden` runs them as the merge queue does (.github/workflows/queue-goldens.yml):
//! one build, then the golden shards, the WebAssembly goldens' shards and, when every golden's
//! VIR is compared ([`Plan::vir_identity_pr`]), the VIR identity's shards, each a job of its own on
//! Linux. A pull request that selects only some goldens keeps the single `golden` job: its build
//! is most of the work, and one more build for shards would cost more than it saves.

use crate::plan::{Goldens, Plan, Veltc};

/// How many jobs run the tests of a pull request that selects every test of `veltc`: each then
/// takes 10 to 18 minutes, about as long as the golden shards beside them.
const TEST_SHARDS: usize = 6;

/// How many jobs compare every golden's VIR, std loaded up front and on demand
/// (crates/veltc/tests/eager_std_identity.rs, `VELT_VIR_IDENTITY=all`), in a pull request that
/// touches the code loading std on demand. In the golden shards it would add a third of the whole
/// comparison to each (the sample's share already takes about 18 of a Linux shard's minutes), so
/// it runs beside them instead: every golden is the sample eight times over. In three jobs it took
/// 46 and 52 minutes, and the third was cancelled at the 60 of its limit, its runner 1.4 times
/// slower than the first's (2026-12-26).
pub const IDENTITY_SHARDS: usize = 5;

/// How many jobs check the goldens, and the WebAssembly goldens, of such a pull request: in debug
/// mode only, and nobody waits for it as the pull requests of a train wait, so half the queue's
/// shards, whose setup then costs half as much.
const GOLDEN_SHARDS: usize = 6;
const WASM_SHARDS: usize = 4;

/// The `$GITHUB_OUTPUT` lines for a pull request's tests and goldens: `pr_parts`, the parts of
/// ci.yml's `pr` matrix (`steps` instead of `test`, and no `golden`, when shards run them),
/// `pr_test_shards`, the shards `pr-tests` runs (`VELT_TEST_SHARD` values; `[]`: the `test` job
/// runs the tests), and `pr_golden_shards`,
/// `pr_wasm_shards`, `pr_identity_shards`, the shards `pr-golden` runs (`VELT_GOLDEN_SHARD`,
/// `VELT_WASM_SHARD` values; `[]` for none: all three are `[]` unless every golden is selected).
pub fn github_lines(plan: &Plan) -> String {
    let every = plan.goldens == Goldens::All;
    let golden = every.then_some(GOLDEN_SHARDS);
    let wasm = (every && plan.wasm_goldens()).then_some(WASM_SHARDS);
    let identity = (every && plan.vir_identity_pr() == "all").then_some(IDENTITY_SHARDS);
    let tests = (plan.veltc == Veltc::All).then_some(TEST_SHARDS);
    let test_part = if tests.is_some() { "steps" } else { "test" };
    let golden_part = if every { "" } else { ",\"golden\"" };
    format!(
        "pr_parts=[\"lint\",\"{test_part}\"{golden_part}]\npr_test_shards={}\n\
         pr_golden_shards={}\npr_wasm_shards={}\npr_identity_shards={}\n",
        list(tests),
        list(golden),
        list(wasm),
        list(identity)
    )
}

/// `["1/n",…,"n/n"]`, or `[]` for `None`.
fn list(n: Option<usize>) -> String {
    let shards: Vec<String> = (1..=n.unwrap_or(0))
        .map(|i| format!("\"{i}/{}\"", n.unwrap_or(0)))
        .collect();
    format!("[{}]", shards.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn line<'a>(text: &'a str, name: &str) -> &'a str {
        let prefix = format!("{name}=");
        text.lines()
            .find_map(|l| l.strip_prefix(prefix.as_str()))
            .unwrap_or_else(|| panic!("no `{name}` in\n{text}"))
    }

    /// Every golden selected: the `pr` matrix leaves the goldens out, and `pr-golden` runs the
    /// queue's Linux shards, the WebAssembly goldens' too when they are selected, and the VIR
    /// identity's when every golden's VIR is compared.
    #[test]
    fn every_golden_runs_in_shards() {
        let mut plan = Plan::everything("test");
        plan.vir_identity_all = true;
        let text = github_lines(&plan);
        assert_eq!(list(Some(2)), r#"["1/2","2/2"]"#);
        assert_eq!(line(&text, "pr_parts"), r#"["lint","steps"]"#);
        assert_eq!(line(&text, "pr_golden_shards"), list(Some(GOLDEN_SHARDS)));
        assert_eq!(line(&text, "pr_wasm_shards"), list(Some(WASM_SHARDS)));
        assert_eq!(
            line(&text, "pr_identity_shards"),
            list(Some(IDENTITY_SHARDS))
        );
        // The sample (one golden in 8) runs in the golden shards, as in the queue.
        plan.vir_identity_all = false;
        assert_eq!(line(&github_lines(&plan), "pr_identity_shards"), "[]");
        // No WebAssembly code changed: no WebAssembly shards.
        plan.skip_wasm_goldens();
        let text = github_lines(&plan);
        assert_eq!(line(&text, "pr_wasm_shards"), "[]");
        assert_eq!(line(&text, "pr_golden_shards"), list(Some(GOLDEN_SHARDS)));
    }

    /// Some goldens, or none: the single `golden` job of the `pr` matrix, no shards.
    #[test]
    fn some_goldens_keep_the_single_job() {
        let mut plan = Plan::everything("test");
        plan.vir_identity_all = true;
        plan.goldens = Goldens::Matching(BTreeSet::from(["m1/strings".to_string()]));
        for goldens in [plan.goldens.clone(), Goldens::None] {
            plan.goldens = goldens;
            let text = github_lines(&plan);
            assert_eq!(line(&text, "pr_parts"), r#"["lint","steps","golden"]"#);
            for shards in ["pr_golden_shards", "pr_wasm_shards", "pr_identity_shards"] {
                assert_eq!(line(&text, shards), "[]", "{shards}");
            }
        }
    }

    /// Every test of `veltc` selected: the shards run the tests, and the `pr` matrix the other
    /// steps. Fewer: the `test` job runs both, and there are no shards.
    #[test]
    fn many_tests_run_in_shards_and_few_in_one_job() {
        let mut plan = Plan::everything("test");
        plan.goldens = Goldens::None;
        // A change to a compiler crate selects them without selecting everything.
        plan.full = false;
        plan.all_tests = false;
        let text = github_lines(&plan);
        assert_eq!(line(&text, "pr_parts"), r#"["lint","steps","golden"]"#);
        assert_eq!(line(&text, "pr_test_shards"), list(Some(TEST_SHARDS)));
        for few in [
            Veltc::None,
            Veltc::Some(BTreeSet::from(["lint".to_string()])),
        ] {
            plan.veltc = few;
            let text = github_lines(&plan);
            assert_eq!(line(&text, "pr_parts"), r#"["lint","test","golden"]"#);
            assert_eq!(line(&text, "pr_test_shards"), "[]");
        }
        plan.goldens = Goldens::All;
        let text = github_lines(&plan);
        assert_eq!(line(&text, "pr_parts"), r#"["lint","test"]"#);
    }

    /// `pr-tests` passes the shards and the change's own selection to queue-tests.yml, whose build
    /// and shards both use it; the changed tests repeat under load in whichever of `test` and
    /// `steps` runs; the `ci` check fails when the shards were planned but did not pass.
    #[test]
    fn the_workflows_run_the_test_shards() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |path: &str| std::fs::read_to_string(root.join(path)).expect("workflow");
        let ci = read(".github/workflows/ci.yml");
        let job = ci
            .split("\n  pr-tests:\n")
            .nth(1)
            .expect("ci.yml: pr-tests");
        let job = job.split("\n\n").next().unwrap();
        for want in [
            "uses: ./.github/workflows/queue-tests.yml",
            "shards: ${{ needs.pr-plan.outputs.pr_test_shards }}",
            "select: --base HEAD^1${{ ",
            "fail-fast: false",
        ] {
            assert!(job.contains(want), "ci.yml's pr-tests lacks `{want}`");
        }
        for want in [
            "pr_test_shards: ${{ steps.plan.outputs.pr_test_shards }}",
            "if: matrix.part == 'test' || matrix.part == 'steps'\n        run: >-\n          xvfb-run",
            "[ \"${{ needs.pr-plan.outputs.pr_test_shards }}\" != '[]' ]",
            "[ \"${{ needs.pr-tests.result }}\" != success ]",
        ] {
            assert_eq!(ci.matches(want).count(), 1, "ci.yml: `{want}`");
        }
        let tests = read(".github/workflows/queue-tests.yml");
        for (want, count) in [
            ("cargo xtask check $SELECT --part ", 3),
            ("cargo xtask check ", 3),
            ("SELECT: ${{ inputs.select }}", 1),
            // The plan of a change needs its base.
            ("fetch-depth: 2", 3),
            ("uses: actions/checkout@v4", 3),
            ("if: failure() && inputs.fail-fast", 3),
            ("uses: ./.github/actions/fail-fast", 3),
            ("fail-fast: ${{ inputs.fail-fast }}", 1),
            (
                "VELT_NEXTEST_PROFILE: ${{ inputs.fail-fast && 'queue' || 'ci' }}",
                2,
            ),
        ] {
            let found = tests.lines().filter(|l| !l.trim_start().starts_with('#'));
            let found = found.filter(|l| l.contains(want)).count();
            assert_eq!(found, count, "queue-tests.yml: `{want}`");
        }
    }

    /// ci.yml takes the `pr` matrix's parts from the plan and passes the shards to
    /// queue-goldens.yml, which leaves the VIR identity to its own shards when they are given;
    /// the `ci` check fails when the shards were planned but did not pass.
    #[test]
    fn the_workflows_run_the_shards() {
        let read = |path: &str| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            std::fs::read_to_string(root.join(path)).expect("workflow")
        };
        let ci = read(".github/workflows/ci.yml");
        for want in [
            "part: ${{ fromJSON(needs.pr-plan.outputs.pr_parts) }}",
            "pr_golden_shards: ${{ steps.plan.outputs.pr_golden_shards }}",
            "shards: ${{ needs.pr-plan.outputs.pr_golden_shards }}",
            "wasm_shards: ${{ needs.pr-plan.outputs.pr_wasm_shards }}",
            "identity_shards: ${{ needs.pr-plan.outputs.pr_identity_shards }}",
            "vir_identity: ${{ needs.pr-plan.outputs.vir_identity_pr }}",
            "fast: true",
            "needs.pr-golden.result }}\" != success",
        ] {
            assert!(ci.contains(want), "ci.yml lacks `{want}`");
        }
        let goldens = read(".github/workflows/queue-goldens.yml");
        for want in [
            "VELT_VIR_IDENTITY: ${{ inputs.identity_shards != '[]' && 'skip' || inputs.vir_identity }}",
            "cargo xtask check --full --part identity --archive golden.tar",
            "${{ inputs.fast && '--fast' || '' }}",
            "[ \"$IDENTITY\" != true ] || [ \"$IDENTITY_SHARDS\" = success ] || exit 1",
        ] {
            assert!(goldens.contains(want), "queue-goldens.yml lacks `{want}`");
        }
    }
}
