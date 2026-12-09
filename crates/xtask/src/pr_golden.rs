//! A pull request's goldens in shards (#4672). When the plan selects every golden, the goldens,
//! the WebAssembly goldens and the VIR identity no longer fit one job's time limit on a hosted
//! runner (a change to std's hooks ran past 210 minutes, its WebAssembly part alone 6,443 s), so
//! ci.yml's `pr-golden` runs them as the merge queue does (.github/workflows/queue-goldens.yml):
//! one build, then the golden shards, the WebAssembly goldens' shards and, when every golden's
//! VIR is compared ([`Plan::vir_identity_pr`]), the VIR identity's shards, each a job of its own on
//! Linux. A pull request that selects only some goldens keeps the single `golden` job: its build
//! is most of the work, and one more build for shards would cost more than it saves.

use crate::os;
use crate::plan::{Goldens, Plan};

/// The runner a pull request's goldens run on (pull requests check Linux only).
const PR_OS: &str = "ubuntu-latest";

/// How many jobs compare every golden's VIR, std loaded up front and on demand
/// (crates/veltc/tests/eager_std_identity.rs, `VELT_VIR_IDENTITY=all`), in a pull request that
/// touches the code loading std on demand. In the golden shards it would add a third of the whole
/// comparison to each (the sample's share already takes about 18 of a Linux shard's minutes), so
/// it runs beside them instead: every golden is the sample eight times over.
pub const IDENTITY_SHARDS: usize = 3;

/// The `$GITHUB_OUTPUT` lines for a pull request's goldens: `pr_parts`, the parts of ci.yml's `pr`
/// matrix (without `golden` when the shards run them), and `pr_golden_shards`,
/// `pr_wasm_shards`, `pr_identity_shards`, the shards `pr-golden` runs (`VELT_GOLDEN_SHARD`,
/// `VELT_WASM_SHARD` values; `[]` for none: all three are `[]` unless every golden is selected).
pub fn github_lines(plan: &Plan) -> String {
    let every = plan.goldens == Goldens::All;
    let golden = every.then(|| count(os::GOLDEN_SHARDS));
    let wasm = (every && plan.wasm_goldens()).then(|| count(os::WASM_SHARDS));
    let identity = (every && plan.vir_identity_pr() == "all").then_some(IDENTITY_SHARDS);
    let parts = match every {
        true => r#"["lint","test"]"#,
        false => r#"["lint","test","golden"]"#,
    };
    format!(
        "pr_parts={parts}\npr_golden_shards={}\npr_wasm_shards={}\npr_identity_shards={}\n",
        list(golden),
        list(wasm),
        list(identity)
    )
}

/// The shard count of [`PR_OS`] in `table` (one if it has none).
fn count(table: &[(&str, usize)]) -> usize {
    table
        .iter()
        .find(|(name, _)| *name == PR_OS)
        .map_or(1, |&(_, n)| n)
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
        assert_eq!(line(&text, "pr_parts"), r#"["lint","test"]"#);
        assert_eq!(
            line(&text, "pr_golden_shards"),
            list(Some(count(os::GOLDEN_SHARDS)))
        );
        assert_eq!(
            line(&text, "pr_wasm_shards"),
            list(Some(count(os::WASM_SHARDS)))
        );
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
        assert_eq!(
            line(&text, "pr_golden_shards"),
            list(Some(count(os::GOLDEN_SHARDS)))
        );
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
            assert_eq!(line(&text, "pr_parts"), r#"["lint","test","golden"]"#);
            for shards in ["pr_golden_shards", "pr_wasm_shards", "pr_identity_shards"] {
                assert_eq!(line(&text, shards), "[]", "{shards}");
            }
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

    /// The pull request's shards are the queue's Linux shards (`os::golden_shards_json`), and the
    /// lists cover 1/n to n/n.
    #[test]
    fn the_shards_are_the_queues_linux_shards() {
        for (table, json) in [
            (os::GOLDEN_SHARDS, os::golden_shards_json(&[PR_OS])),
            (os::WASM_SHARDS, os::wasm_shards_json(&[PR_OS])),
        ] {
            let n = count(table);
            assert!(n > 1, "{json}");
            assert_eq!(json, format!("{{\"{PR_OS}\":{}}}", list(Some(n))));
        }
        assert_eq!(list(Some(2)), r#"["1/2","2/2"]"#);
        assert_eq!(list(None), "[]");
    }
}
