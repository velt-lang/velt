//! bench/compile/scale/yardstick.py's report against its targets (targets.tsv, the budgets
//! before #2196): every measured row that has a target is listed with the target, the measured
//! value and the change, and a target never fails the run. Checked on a saved measurement
//! (`--reuse`), so neither velt nor valgrind runs.

use std::path::{Path, PathBuf};
use std::process::Command;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/compile/scale/yardstick.py")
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

#[test]
fn a_warm_build_may_have_no_functions_to_optimize() {
    let Some(python) = python() else {
        assert!(std::env::var_os("CI").is_none(), "no Python 3");
        return;
    };
    let out = Command::new(python)
        .arg("-B")
        .arg(script().with_file_name("yardstick_test.py"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_report_sets_every_measured_row_against_its_target_and_no_target_fails_the_run() {
    let Some(python) = python() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no Python 3 on this runner for bench/compile/scale/yardstick.py"
        );
        eprintln!("skipping: no Python 3");
        return;
    };
    let dir = std::env::temp_dir().join(format!("xtask-yardstick-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saved = dir.join("app-1000").join("check");
    std::fs::create_dir_all(&saved).unwrap();
    // A check of 1,000 lines: 150k instructions of sema and 100 MB per line, both over their
    // targets; a debug build's target, which nothing measured, is left out.
    std::fs::write(
        saved.join("result.json"),
        r#"{"mode": "check", "size": 1000, "lines": 1000,
            "stages": {"parse": 30000000, "sema": 150000000},
            "instructions": 180000000, "peak_mb": 100}"#,
    )
    .unwrap();
    let targets = dir.join("targets.tsv");
    std::fs::write(
        &targets,
        "# a comment\nbudget\tcheck\t1000\tinstr:sema\t100000\nbudget\tcheck\t1000\tpeak_mb\t80\n\
         budget\tdebug\t1000\tinstr:sema\t1\n",
    )
    .unwrap();
    let md = dir.join("report.md");
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .args(["--reuse", "--check", "--sizes", "1000", "--modes", "check"])
        .arg("--velt")
        .arg(dir.join("no-velt"))
        .arg("--out")
        .arg(&dir)
        .arg("--budgets")
        .arg(dir.join("no-budgets.tsv"))
        .arg("--targets")
        .arg(&targets)
        .arg("--md")
        .arg(&md)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report = std::fs::read_to_string(&md).unwrap().replace("\r\n", "\n");
    let table = report
        .split("#### Against the targets")
        .nth(1)
        .unwrap_or_else(|| panic!("no table of the targets in the report:\n{report}"));
    for row in [
        "| check | 1k | instr:sema | 100,000 | 150,000 | +50.0% |",
        "| check | 1k | peak_mb | 80 | 100 | +25.0% |",
    ] {
        assert!(table.contains(row), "no row `{row}` in:\n{table}");
    }
    assert!(
        !table.contains("| debug |"),
        "a row nothing measured:\n{table}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The nightly's check against the budgets, of the user interface: the instructions, the rounds
/// and the memory each have a row, and the failure says which rose.
#[test]
fn a_rise_over_the_budgets_says_which_of_them_rose() {
    let Some(python) = python() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("xtask-yardstick-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let budgets = dir.join("budgets.tsv");
    let budget = "budget\tui-check\t2\tinstr:all\t100000\nbudget\tui-check\t2\trounds\t6\n\
                  budget\tui-check\t2\tpeak_mb\t400\n";
    let saved = dir.join("ui-2").join("ui-check");
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::write(&budgets, budget).unwrap();
    let cases = [
        ((102_000u64, 6, 430), None),
        (
            (104_000, 6, 400),
            Some("instructions per line rose to 104000, budget 100000 (+3%)"),
        ),
        (
            (100_000, 7, 400),
            Some(
                "rounds of the check (`VELT_SEMA_TIMINGS=1` names each) rose to 7, budget 6 (+0%)",
            ),
        ),
        (
            (100_000, 6, 450),
            Some("peak memory (MB) rose to 450, budget 400 (+10%)"),
        ),
    ];
    for ((instr, rounds, peak), want) in cases {
        let (lines, all) = (300, instr * 300);
        std::fs::write(
            saved.join("result.json"),
            format!(
                r#"{{"mode": "ui-check", "size": 2, "lines": {lines}, "stages": {{"sema": {all}}},
                    "instructions": {all}, "rounds": {rounds}, "peak_mb": {peak}}}"#
            ),
        )
        .unwrap();
        let out = Command::new(python)
            .arg("-I")
            .arg(script())
            .args([
                "--reuse",
                "--check",
                "--modes",
                "ui-check",
                "--ui-sizes",
                "2",
                "--velt",
            ])
            .arg(dir.join("no-velt"))
            .arg("--out")
            .arg(&dir)
            .arg("--budgets")
            .arg(&budgets)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.success(), want.is_none(), "{said}");
        let line = said.lines().find(|l| l.starts_with("yardstick: "));
        let want = want.map(|w| format!("yardstick: ui-check 2: {w}"));
        assert_eq!(line, want.as_deref(), "{said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
