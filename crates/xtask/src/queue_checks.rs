//! The merge queue's and the merge trains' test shards: per OS one job builds the unit and
//! integration tests, and the shards run them from its archive (.github/workflows/queue-tests.yml,
//! `--part nextest` with `--archive` and `VELT_TEST_SHARD=<i>/<n>`). What isn't a nextest test runs
//! beside them in one job per OS (ci.yml's `queue`, `--part lint,steps`: clippy, the doctests,
//! `velt fmt`, std-lint, the VS Code extension, the smoke test).

/// How many jobs run the tests on each OS. A train ends with its longest job, and these counts
/// make the test shards end about when the golden shards do ([`crate::os::GOLDEN_SHARDS`]): in one
/// job the tests alone took 71 (Linux), 129 (Windows) and 89 minutes (macOS) in the train of
/// 2026-12-22 12:19. Linux has 7 because a runner can be half as slow again as the others: with 5,
/// one shard took 30 minutes and the others 20 in the train of 2026-12-23 10:15, with tests that
/// weigh the same in other runs, and smaller shards lose less to it. macOS has 7 because its 5 took
/// 17 to 26 minutes in the train of 2026-12-23 15:55 and ended at 48.9, when Linux was done after
/// 39. Every runner in [`crate::os::QUEUE_OSES`] needs an entry: queue-tests.yml fails when an OS
/// has no shards.
pub const TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 7),
    ("windows-latest", 8),
    ("macos-latest", 7),
];

/// The counts where Windows and macOS check only the OS-sensitive subset
/// (`crates/xtask/src/os_subset.rs`), whose tests are fewer. macOS has 4 because of its 2 one took 56
/// minutes and the other was stopped at the job's 60, with 959 of its 1,115 tests done and none red (the
/// train of 2026-12-28 19:20). Windows has 4 because its 3 took 44, 45 and 52 there, when the longest on
/// Linux took 44: a slow runner would have stopped it too.
const SUBSET_TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 7),
    ("windows-latest", 4),
    ("macos-latest", 4),
];

/// The OSes whose unit tests run in a job of their own, which builds only them, beside the shards of
/// the integration tests (`--part unit` and `--part integration`, check/halves.rs says why). It is
/// one more job per OS, so only where the build of both together is what the train waits for:
/// 23.5 minutes on macOS, then 25 to 31 per shard, when Linux and Windows were done after 35 and
/// 40 (2026-12-23). Then Windows' was the longest: 27 minutes, 14 of them for the test binaries
/// after the libraries and programs, where macOS took 5.6 without the unit tests.
pub const UNIT_APART: &[&str] = &["windows-latest", "macos-latest"];

/// The `queue_test_shards` and `queue_unit_apart` lines for `$GITHUB_OUTPUT`: the shards of each of `oses`, as
/// `{"<os>":["1/n",…,"n/n"]}`. An OS without an entry in the table gets none, which fails the queue
/// (never a silent skip of its tests). `queue_unit_apart` is the list of
/// those of `oses` in [`UNIT_APART`].
pub fn github_line(oses: &[&str], subset: bool) -> String {
    let table = if subset {
        SUBSET_TEST_SHARDS
    } else {
        TEST_SHARDS
    };
    let apart: Vec<String> = UNIT_APART
        .iter()
        .filter(|os| oses.contains(os))
        .map(|os| format!("\"{os}\""))
        .collect();
    format!(
        "queue_test_shards={}\nqueue_unit_apart=[{}]\n",
        crate::os::shards_json(table, oses),
        apart.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::QUEUE_OSES;

    #[test]
    fn each_os_gets_every_test_shard() {
        for (subset, table) in [(false, TEST_SHARDS), (true, SUBSET_TEST_SHARDS)] {
            let line = github_line(QUEUE_OSES, subset);
            for os in QUEUE_OSES {
                let n = table.iter().find(|(name, _)| name == os).unwrap().1;
                assert!(n >= 1, "{os} has no shards");
                let shards: Vec<String> = (1..=n).map(|i| format!("\"{i}/{n}\"")).collect();
                let want = format!("\"{os}\":[{}]", shards.join(","));
                assert!(line.contains(&want), "{line}");
            }
        }
    }

    #[test]
    fn only_the_oses_checked_get_shards() {
        let none = "queue_test_shards={}\nqueue_unit_apart=[]\n";
        assert_eq!(github_line(&[], false), none);
        let linux = github_line(&["ubuntu-latest"], true);
        assert!(!linux.contains("windows") && linux.contains(r#""7/7""#));
        // No entry in the table: no shard, which queue-tests.yml refuses.
        assert_eq!(github_line(&["other"], false), none);
        let mac = github_line(&["ubuntu-latest", "macos-latest"], false);
        assert!(
            mac.ends_with("\nqueue_unit_apart=[\"macos-latest\"]\n"),
            "{mac}"
        );
        let all = github_line(QUEUE_OSES, false);
        assert!(
            all.ends_with("\nqueue_unit_apart=[\"windows-latest\",\"macos-latest\"]\n"),
            "{all}"
        );
    }

    /// The workflow's jobs fail closed, and the queue's result waits for them.
    #[test]
    fn the_queue_waits_for_the_build_and_every_shard() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
        let ci = read(".github/workflows/ci.yml");
        for want in [
            "queue_test_shards: ${{ steps.plan.outputs.queue_test_shards || '{}' }}",
            "shards: ${{ toJSON(fromJSON(needs.queue-plan.outputs.queue_test_shards)[matrix.os]) }}",
            "queue_unit_apart: ${{ steps.plan.outputs.queue_unit_apart || '[]' }}",
            "unit_apart: ${{ contains(fromJSON(needs.queue-plan.outputs.queue_unit_apart), matrix.os) }}",
            "queue-plan, queue, queue-tests, queue-golden,",
            "[ \"${{ needs.queue-tests.result }}\" = success ]",
        ] {
            assert_eq!(ci.matches(want).count(), 1, "ci.yml: `{want}`");
        }
        let tests = read(".github/workflows/queue-tests.yml");
        for want in [
            "== [range(1; $n + 1) | [., $n]])'",
            "shard: ${{ fromJSON(inputs.shards) }}",
            "needs: [build, shard, unit]\n    if: always()",
            "[ \"$BUILD\" = success ] && [ \"$SHARDS\" = success ]",
            // The build and the shards leave the unit tests out exactly when their job runs.
            "if: ${{ inputs.unit_apart }}",
            "PART: ${{ inputs.unit_apart && 'integration' || 'nextest' }}",
            "UNIT_WANTED: ${{ inputs.unit_apart && 'success' || 'skipped' }}",
            "[ \"$UNIT\" = \"$UNIT_WANTED\" ]",
            "--part \"$PART\" --pack tests.tar.zst",
            "--part \"$PART\" --archive tests.tar.zst",
            "run: cargo xtask check $SELECT --part unit\n",
        ] {
            assert_eq!(tests.matches(want).count(), 1, "queue-tests.yml: `{want}`");
        }
    }
}

#[cfg(all(test, unix))]
mod tree_check_tests;
