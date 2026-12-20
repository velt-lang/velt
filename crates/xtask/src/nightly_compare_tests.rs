//! bench/nightly_compare.py, the table bench/nightly.sh prints and the pull request's benchmark
//! check (`pr-bench`) fails on: a benchmark more than the limit over the baseline fails, more
//! than `--warn` is marked grown and passes, the check of std is compared per code line, and a
//! benchmark the baseline lacks is new. Checked on hand-written counts files, so nothing is
//! built or run.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/nightly_compare.py")
}

/// A Python 3 to run the script with: `python3`, or `python` on Windows runners.
fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .args(["-I", "-c", "import sys; assert sys.version_info >= (3, 8)"])
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// The script on a baseline and new counts (each `name\tinstructions\tms[\tlines]` per row),
/// with the limit and the warning.
fn compare(name: &str, base: &str, new: &str, warn: &str) -> Option<Output> {
    let Some(python) = python() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no Python 3 on this runner for bench/nightly_compare.py"
        );
        eprintln!("skipping: no Python 3");
        return None;
    };
    let dir = std::env::temp_dir().join(format!(
        "xtask-nightly-compare-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("base.tsv"), base).unwrap();
    std::fs::write(dir.join("new.tsv"), new).unwrap();
    std::fs::write(dir.join("node.tsv"), "").unwrap();
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .arg(dir.join("new.tsv"))
        .arg(dir.join("base.tsv"))
        .arg("3")
        .arg(dir.join("node.tsv"))
        .arg(warn)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Some(out)
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

const BASE: &str = "hot_loop\t100000000\t10\nasync/root_yields\t200000000\t20\n\
                    compile/check_all_std\t1000000000\t900\t100000\n";

#[test]
fn a_benchmark_past_the_limit_fails() {
    let new = "hot_loop\t104000000\t10\nasync/root_yields\t200000000\t20\n\
               compile/check_all_std\t1000000000\t900\t100000\n";
    let Some(out) = compare("fail", BASE, new, "0.5") else {
        return;
    };
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("| hot_loop | 104.0 | 100.0 | +4.00% **regression** | 10 |"),
        "{t}"
    );
    assert!(
        t.contains("more than 3% more instructions than the baseline: hot_loop."),
        "{t}"
    );
}

#[test]
fn a_growth_past_the_warning_is_marked_and_passes() {
    let new = "hot_loop\t101000000\t10\nasync/root_yields\t200400000\t20\n\
               compile/check_all_std\t1000000000\t900\t100000\n";
    let Some(out) = compare("warn", BASE, new, "0.5") else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("| hot_loop | 101.0 | 100.0 | +1.00% grew | 10 |"),
        "{t}"
    );
    // +0.2%: under the warning.
    assert!(
        t.contains("| async/root_yields | 200.4 | 200.0 | +0.20% | 20 |"),
        "{t}"
    );
    assert!(
        t.contains("1 benchmark(s) execute more than 0.5% more instructions"),
        "{t}"
    );
    // No warning asked for (the nightly): nothing is marked.
    let Some(out) = compare("no-warn", BASE, new, "") else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(!t.contains("grew"), "{t}");
}

#[test]
fn the_check_of_std_is_compared_per_code_line_and_a_new_benchmark_is_new() {
    // std grew by 5% and its check by 5%: no change per line.
    let new = "hot_loop\t100000000\t10\nasync/root_yields\t200000000\t20\n\
               compile/check_all_std\t1050000000\t900\t105000\nnew_one\t5000000\t1\n";
    let Some(out) = compare("std", BASE, new, "0.5") else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("(per code line of std: 100000 -> 105000 lines) | 1050.0 | 1000.0 | +0.00% |"),
        "{t}"
    );
    assert!(t.contains("| new_one | 5.0 | - | new | 1 |"), "{t}");
}

/// ci.yml runs `pr-bench` on the plan's output, compares with the base's counts, and the `ci`
/// job waits for it (the gates' loop itself is yard_gate_tests.rs's).
#[test]
fn ci_runs_the_benchmark_check_where_the_plan_says_and_waits_for_it() {
    let ci = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml"),
    )
    .unwrap();
    for want in [
        "bench: ${{ steps.plan.outputs.bench }}",
        "if: needs.pr-plan.outputs.bench == 'true'",
        "bench/nightly.sh --counts \"$RUNNER_TEMP/head.tsv\" --baseline \"$RUNNER_TEMP/base.tsv\"",
        "pr-yardstick, pr-bench]",
        "\"${{ needs.pr-bench.result }}\"",
    ] {
        assert!(ci.contains(want), "ci.yml lacks `{want}`");
    }
}
