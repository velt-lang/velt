//! The merge queue's and the merge trains' test shards: per OS one job builds the unit and
//! integration tests, and the shards run them from its archive (.github/workflows/queue-tests.yml,
//! `--part nextest` with `--archive` and `VELT_TEST_SHARD=<i>/<n>`). What isn't a nextest test runs
//! beside them in one job per OS (ci.yml's `queue`, `--part lint,steps`: clippy, the doctests,
//! `velt fmt`, std-lint, the VS Code extension, the smoke test).

/// How many jobs run the tests on each OS. A train ends with its longest job, and these counts
/// make the test shards end about when the golden shards do ([`crate::os::GOLDEN_SHARDS`]): in one
/// job the tests alone took 71 (Linux), 129 (Windows) and 89 minutes (macOS) in the train of
/// 2026-12-22 12:19. Every runner in [`crate::os::QUEUE_OSES`] needs an entry: queue-tests.yml
/// fails when an OS has no shards.
pub const TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 6),
    ("windows-latest", 10),
    ("macos-latest", 6),
];

/// The counts where Windows and macOS check only the OS-sensitive subset
/// (`crates/xtask/src/os_subset.rs`), whose tests are fewer.
const SUBSET_TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 6),
    ("windows-latest", 4),
    ("macos-latest", 2),
];

/// The `queue_test_shards` line for `$GITHUB_OUTPUT`: the shards of each of `oses`, as
/// `{"<os>":["1/n",…,"n/n"]}`. An OS without an entry in the table gets none, which fails the queue
/// (never a silent skip of its tests).
pub fn github_line(oses: &[&str], subset: bool) -> String {
    let table = if subset {
        SUBSET_TEST_SHARDS
    } else {
        TEST_SHARDS
    };
    format!(
        "queue_test_shards={}\n",
        crate::os::shards_json(table, oses)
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
        assert_eq!(github_line(&[], false), "queue_test_shards={}\n");
        let linux = github_line(&["ubuntu-latest"], true);
        assert!(!linux.contains("windows") && linux.contains(r#""6/6""#));
        // No entry in the table: no shard, which queue-tests.yml refuses.
        assert_eq!(github_line(&["other"], false), "queue_test_shards={}\n");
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
            "queue-plan, queue, queue-tests, queue-golden,",
            "[ \"${{ needs.queue-tests.result }}\" = success ]",
        ] {
            assert_eq!(ci.matches(want).count(), 1, "ci.yml: `{want}`");
        }
        let tests = read(".github/workflows/queue-tests.yml");
        for want in [
            "== [range(1; $n + 1) | [., $n]])'",
            "shard: ${{ fromJSON(inputs.shards) }}",
            "needs: [build, shard]\n    if: always()",
            "[ \"$BUILD\" = success ] && [ \"$SHARDS\" = success ]",
        ] {
            assert_eq!(tests.matches(want).count(), 1, "queue-tests.yml: `{want}`");
        }
    }
}
