//! The merge queue's and the merge trains' `check` jobs (ci.yml's `queue`, `check_jobs`): per OS
//! the unit and integration tests in shards (`--part nextest` with `VELT_TEST_SHARD=<i>/<n>`),
//! and one job that lints and runs the steps that aren't nextest tests (`--part lint,steps`:
//! doctests, `velt fmt`, std-lint, the VS Code extension, the smoke test). One job per OS ran
//! `--part lint,test` until 2026-12: these run the same steps, each once.
//!
//! Each shard builds the tests for itself (10 minutes on Linux, 15 on macOS, 15 to 24 on
//! Windows), so more shards save less and less of a train's time.

/// How many jobs run the tests on each OS. A train ends with its longest job, and the golden
/// shards take 43 (Linux), 52 (Windows) and 66 minutes (macOS): these counts make the test shards
/// about as long. In one job the tests alone took 71, 129 and 89 minutes (the train of 2026-12-22
/// 12:19). macOS gets two: its runners are the scarce ones, no more than 5 were seen at once, and
/// with the lint job and two golden shards that is all of them. Every runner in
/// [`crate::os::QUEUE_OSES`] needs an entry: ci.yml's `queue-plan` fails when an OS has no shards.
pub const TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 3),
    ("windows-latest", 5),
    ("macos-latest", 2),
];

/// The counts where Windows and macOS check only the OS-sensitive subset
/// (`crates/xtask/src/os_subset.rs`), whose tests are fewer.
const SUBSET_TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 3),
    ("windows-latest", 2),
    ("macos-latest", 1),
];

/// The `check_jobs` line for `$GITHUB_OUTPUT`: the jobs of `oses` as the entries of a matrix, a
/// JSON list of `{"os","name","part","shard"}`. An OS without an entry in the table gets no
/// test shard, which fails the queue (never a silent skip of its tests).
pub fn github_line(oses: &[&str], subset: bool) -> String {
    let table = if subset {
        SUBSET_TEST_SHARDS
    } else {
        TEST_SHARDS
    };
    let mut jobs = vec![];
    let mut job = |os: &str, name: &str, part: &str, shard: &str| {
        jobs.push(format!(
            r#"{{"os":"{os}","name":"{name}","part":"{part}","shard":"{shard}"}}"#
        ));
    };
    for os in oses {
        let n = table.iter().find(|(name, _)| name == os).map_or(0, |e| e.1);
        for i in 1..=n {
            job(
                os,
                &format!("tests {i}/{n}"),
                "nextest",
                &format!("{i}/{n}"),
            );
        }
        job(os, "lint", "lint,steps", "");
    }
    format!("check_jobs=[{}]\n", jobs.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::QUEUE_OSES;

    #[test]
    fn each_os_gets_every_test_shard_and_one_lint_job() {
        for subset in [false, true] {
            let table = if subset {
                SUBSET_TEST_SHARDS
            } else {
                TEST_SHARDS
            };
            let line = github_line(QUEUE_OSES, subset);
            for os in QUEUE_OSES {
                let n = table.iter().find(|(name, _)| name == os).unwrap().1;
                assert!(n >= 1, "{os} has no shards");
                let of_os = |rest: &str| line.matches(&format!(r#""os":"{os}",{rest}"#)).count();
                for i in 1..=n {
                    let shard =
                        format!(r#""name":"tests {i}/{n}","part":"nextest","shard":"{i}/{n}"}}"#);
                    assert_eq!(of_os(&shard), 1, "{line}");
                }
                let lint = r#""name":"lint","part":"lint,steps","shard":""}"#;
                assert_eq!(of_os(lint), 1, "{line}");
                assert_eq!(of_os(""), n + 1, "{line}");
            }
        }
    }

    #[test]
    fn only_the_oses_checked_get_jobs() {
        assert_eq!(github_line(&[], false), "check_jobs=[]\n");
        let linux = github_line(&["ubuntu-latest"], true);
        assert!(!linux.contains("windows") && linux.contains(r#""shard":"3/3""#));
        // No entry in the table: no shard, which queue-plan's check refuses.
        assert!(!github_line(&["other"], false).contains("nextest"));
    }
}

#[cfg(all(test, unix))]
mod tree_check_tests;
