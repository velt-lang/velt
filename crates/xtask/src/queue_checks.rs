//! The merge queue's, the merge trains' and the after-merge gate's test shards: per OS one job builds the unit and
//! integration tests, and the shards run them from its archive (.github/workflows/queue-tests.yml,
//! `--part nextest` with `--archive` and `VELT_TEST_SHARD=<i>/<n>`). What isn't a nextest test runs
//! beside them in one job per OS (ci.yml's `queue`, main-gate.yml's `check`, `--part lint,steps`: clippy, the doctests,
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
///
/// With how many such jobs, each of which builds them all and runs every n-th. Windows has 2: its
/// one job took 36.6 and 59.5 minutes in the trains of 2026-12-29 and was stopped at the job's 60 in
/// the next, about 30 of them for the build on a slow runner, with 1,000 of its 4,118 tests to run
/// and none red. On macOS one job reached 60 minutes with 3,322 of 4,682 tests done (2027-01-01).
/// Even without a separate build of the programs, each job still builds the libraries twice,
/// as dependencies and as test binaries.
pub const UNIT_APART: &[(&str, usize)] = &[("windows-latest", 2), ("macos-latest", 2)];

/// The `queue_test_shards` and `queue_unit_shards` lines for `$GITHUB_OUTPUT`: the shards of each of `oses`, as
/// `{"<os>":["1/n",…,"n/n"]}`. An OS without an entry in the table gets none, which fails the queue
/// (never a silent skip of its tests). `queue_unit_shards` has those of [`UNIT_APART`] alike: the test
/// shards of an OS without an entry there run its unit tests.
pub fn github_line(oses: &[&str], subset: bool) -> String {
    let (tests, units) = shards(oses, subset);
    format!("queue_test_shards={tests}\nqueue_unit_shards={units}\n")
}

/// The test shards and the unit tests' jobs of each of `oses`, the two lists of [`github_line`].
/// The after-merge gate takes them too ([`crate::main_plan`]).
pub fn shards(oses: &[&str], subset: bool) -> (String, String) {
    let table = if subset {
        SUBSET_TEST_SHARDS
    } else {
        TEST_SHARDS
    };
    let json = |table| crate::os::shards_json(table, oses);
    (json(table), json(UNIT_APART))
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
        let none = "queue_test_shards={}\nqueue_unit_shards={}\n";
        assert_eq!(github_line(&[], false), none);
        let linux = github_line(&["ubuntu-latest"], true);
        assert!(!linux.contains("windows") && linux.contains(r#""7/7""#));
        // No entry in the table: no shard, which queue-tests.yml refuses.
        assert_eq!(github_line(&["other"], false), none);
        for subset in [false, true] {
            let mac = github_line(&["ubuntu-latest", "macos-latest"], subset);
            assert!(
                mac.ends_with("\nqueue_unit_shards={\"macos-latest\":[\"1/2\",\"2/2\"]}\n"),
                "{mac}"
            );
        }
        let all = github_line(QUEUE_OSES, false);
        assert!(
            all.ends_with(
                "\nqueue_unit_shards={\"windows-latest\":[\"1/2\",\"2/2\"],\"macos-latest\":[\"1/2\",\"2/2\"]}\n"
            ),
            "{all}"
        );
    }

    /// The script of the build job's first step says which lists of shards it takes: every one of 1/n
    /// to n/n in order, and for the unit tests also none (`null`), where the test shards run them.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_list_that_leaves_a_share_out_fails_the_queue() {
        // (The step runs in CI, whose machines have jq.)
        let jq = std::process::Command::new("jq").arg("--version").output();
        if jq.is_err() && std::env::var_os("CI").is_none() {
            return;
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(root.join(".github/workflows/queue-tests.yml")).unwrap();
        let step = text.split("name: the shards cover every test").nth(1);
        let script = step.and_then(|s| s.split("run: |\n").nth(1)).unwrap();
        let script = script.split("      - uses:").next().unwrap();
        let script = script.replace("${{ inputs.os }}", "windows-latest");
        let passes = |shards: &str, unit: &str| {
            let mut sh = std::process::Command::new("bash");
            sh.args(["-e", "-c", &script]);
            sh.env("SHARDS", shards).env("UNIT_SHARDS", unit);
            sh.output().unwrap().status.success()
        };
        let (one, two) = (r#"["1/1"]"#, "[\n  \"1/2\",\n  \"2/2\"\n]");
        for (shards, unit) in [(one, "null"), (one, one), (two, two), (two, one)] {
            assert!(passes(shards, unit), "{shards} {unit}");
        }
        let short = [
            "",
            "[]",
            "{}",
            r#"["1/2"]"#,
            r#"["2/2"]"#,
            r#"["1/2","1/2"]"#,
            r#"["1/2","2/2","2/2"]"#,
            r#"["1/3","2/3"]"#,
            r#"["none"]"#,
        ];
        for list in short {
            assert!(!passes(one, list), "unit tests: {list}");
            assert!(!passes(list, one), "tests: {list}");
        }
        assert!(!passes("null", one));
    }

    #[test]
    fn only_the_macos_unit_jobs_get_more_time() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(root.join(".github/workflows/queue-tests.yml")).unwrap();
        let timeout = |job: &str| {
            let header = format!("  {job}:");
            text.lines()
                .skip_while(|line| *line != header)
                .skip(1)
                .take_while(|line| line.is_empty() || line.starts_with("    "))
                .find_map(|line| line.strip_prefix("    timeout-minutes: "))
                .unwrap()
        };
        assert_eq!(timeout("build"), "${{ inputs.job-timeout }}");
        assert_eq!(timeout("shard"), "${{ inputs.job-timeout }}");
        assert_eq!(
            timeout("unit"),
            "${{ inputs.os == 'macos-latest' && 90 || inputs.job-timeout }}"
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
            "queue_unit_shards: ${{ steps.plan.outputs.queue_unit_shards || '{}' }}",
            "unit_shards: ${{ toJSON(fromJSON(needs.queue-plan.outputs.queue_unit_shards)[matrix.os]) }}",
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
            // The build and the shards leave the unit tests out exactly when their jobs run.
            "if: ${{ inputs.unit_shards != 'null' }}",
            "PART: ${{ inputs.unit_shards != 'null' && 'integration' || 'nextest' }}",
            "UNIT_WANTED: ${{ inputs.unit_shards != 'null' && 'success' || 'skipped' }}",
            "shard: ${{ fromJSON(inputs.unit_shards != 'null' && inputs.unit_shards || '[\"none\"]') }}",
            "VELT_TEST_SHARD: ${{ matrix.shard }}\n        run: cargo xtask check $SELECT --part unit\n",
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
