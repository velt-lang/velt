//! bench/compile/scale/yard_gate.py, the pull request's yardstick check: a stage more than 3%
//! over the base fails, more than 0.5% warns, the head over the nightly's budgets fails unless
//! the change is accepted (`--accepted`), which never covers a growth past 3%. One more round of
//! the check fails, and so does a tenth more memory. Checked on saved measurements, so neither velt
//! nor valgrind runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/compile/scale/yard_gate.py")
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

/// A debug build of 10,000 lines: `lower` instructions per line, 100 of `tiny` (under 1% of
/// the run), 1,000,000 of the rest.
fn debug_run(dir: &Path, lower: u64, tiny: u64) {
    let saved = dir.join("app-10000").join("debug");
    std::fs::create_dir_all(&saved).unwrap();
    let (lower, tiny, rest) = (lower * 10_000, tiny * 10_000, 1_000_000u64 * 10_000);
    std::fs::write(
        saved.join("result.json"),
        format!(
            r#"{{"mode": "debug", "size": 10000, "lines": 10000,
                "stages": {{"lower": {lower}, "tiny": {tiny}, "rest": {rest}}},
                "instructions": {}}}"#,
            lower + tiny + rest
        ),
    )
    .unwrap();
}

/// The gate on a base whose `lower` is 100,000 instructions per line and a head with `lower`
/// and `tiny`, against a budget of `budget` for `lower`.
fn gate(name: &str, lower: u64, tiny: u64, budget: u64, accepted: bool) -> Option<Output> {
    gate_on(name, 100_000, lower, tiny, budget, accepted)
}

/// `gate` on a base whose `lower` is `base` instructions per line.
fn gate_on(
    name: &str,
    base: u64,
    lower: u64,
    tiny: u64,
    budget: u64,
    accepted: bool,
) -> Option<Output> {
    let Some(python) = python() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no Python 3 on this runner for bench/compile/scale/yard_gate.py"
        );
        eprintln!("skipping: no Python 3");
        return None;
    };
    let dir = std::env::temp_dir().join(format!("xtask-yard-gate-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    debug_run(&dir.join("base"), base, 100);
    debug_run(&dir.join("head"), lower, tiny);
    let budgets = dir.join("budgets.tsv");
    std::fs::write(
        &budgets,
        format!("tolerance\tinstr\t0.03\nbudget\tdebug\t10000\tinstr:lower\t{budget}\n"),
    )
    .unwrap();
    let mut cmd = Command::new(python);
    cmd.arg("-I")
        .arg(script())
        .arg("--base")
        .arg(dir.join("base"))
        .arg("--head")
        .arg(dir.join("head"))
        .arg("--budgets")
        .arg(&budgets)
        .arg("--github");
    if accepted {
        cmd.arg("--accepted");
    }
    let out = cmd.output().unwrap();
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

#[test]
fn a_small_growth_warns_and_passes() {
    let Some(out) = gate("small", 101_000, 100, 200_000, false) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(
        t.contains("::warning title=yardstick::debug 10k: instructions per line of the stage `lower` rose +1.00% against the base"),
        "{t}"
    );
    assert!(!t.contains("::error"), "{t}");
}

#[test]
fn a_growth_past_three_percent_fails_and_no_acceptance_covers_it() {
    for accepted in [false, true] {
        let Some(out) = gate("large", 104_000, 100, 200_000, accepted) else {
            return;
        };
        let t = text(&out);
        assert!(!out.status.success(), "accepted {accepted}: {t}");
        assert!(
            t.contains("::error title=yardstick::debug 10k: instructions per line of the stage `lower` rose +4.00% against the base"),
            "{t}"
        );
    }
}

#[test]
fn the_heads_budgets_fail_unless_accepted() {
    // 2% over the base (a warning), which takes it 4% over the budget (tolerance 3%) that the
    // base was 2% over.
    let Some(out) = gate("budget", 102_000, 100, 98_000, false) else {
        return;
    };
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains(
            "::error title=yardstick::debug 10000: instructions per line of the stage `lower`"
        ),
        "{t}"
    );
    let Some(out) = gate("budget-accepted", 102_000, 100, 98_000, true) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("(accepted: ci:yardstick-accepted)"), "{t}");
}

#[test]
fn a_budget_main_is_over_already_only_warns() {
    // The base 5% over the budget (tolerance 3%), and the head a little over the base: main's
    // excess, which the nightly reports, does not fail every pull request in the area.
    let Some(out) = gate_on("main-over", 105_000, 105_100, 100, 100_000, false) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(!t.contains("::error"), "{t}");
    assert!(
        t.contains(
            "::warning title=yardstick::debug 10000: instructions per line of the stage `lower` 105100 over budget 100000 (+3%) \
             (main is over it too: the nightly's)"
        ),
        "{t}"
    );
    // A growth past the bar still fails.
    let Some(out) = gate_on("main-over-large", 105_000, 109_000, 100, 100_000, true) else {
        return;
    };
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("::error title=yardstick::debug 10k: instructions per line of the stage `lower` rose +3.81% against the base"),
        "{t}"
    );
}

#[test]
fn a_stage_under_one_percent_of_the_run_is_not_compared() {
    // `tiny` grows by half, at 0.01% of the run's instructions.
    let Some(out) = gate("tiny", 100_000, 150, 200_000, false) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(!t.contains("instr:tiny"), "{t}");
}

/// The gate on a check of the user interface of 24 components: `(instructions per line, rounds,
/// peak MB, functions)` of the base and of the head, the head accepted.
fn gate_ui(name: &str, base: (u64, u64, u64, u64), head: (u64, u64, u64, u64)) -> Option<Output> {
    let python = python()?;
    let dir = std::env::temp_dir().join(format!("xtask-yard-gate-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (side, (instr, rounds, peak, functions)) in [("base", base), ("head", head)] {
        let saved = dir.join(side).join("ui-24").join("ui-check");
        std::fs::create_dir_all(&saved).unwrap();
        let all = instr * 5_000;
        std::fs::write(
            saved.join("result.json"),
            format!(
                r#"{{"mode": "ui-check", "size": 24, "lines": 5000, "stages": {{"sema": {all}}},
                    "instructions": {all}, "rounds": {rounds}, "peak_mb": {peak},
                    "functions": {functions}}}"#
            ),
        )
        .unwrap();
    }
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .args(["--github", "--accepted", "--base"])
        .arg(dir.join("base"))
        .arg("--head")
        .arg(dir.join("head"))
        .arg("--budgets")
        .arg(dir.join("none.tsv"))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Some(out)
}

/// The failure names which of them rose, and nothing else.
#[test]
fn one_more_round_or_a_tenth_more_memory_fails_and_says_which() {
    let base = (100_000, 6, 400, 1_000);
    let cases = [
        ("ui-same", (100_000, 6, 430, 1_005), None),
        ("ui-fewer", (90_000, 5, 300, 900), None),
        (
            "ui-rounds",
            (100_000, 7, 400, 1_000),
            Some("rounds of the check (`VELT_SEMA_TIMINGS=1` names each) rose from 6 to 7"),
        ),
        (
            "ui-memory",
            (100_000, 6, 450, 1_000),
            Some("peak memory (MB) rose from 400 to 450"),
        ),
        // As accepted as a budget is: up to 3%.
        ("ui-functions-accepted", (100_000, 6, 400, 1_020), None),
        (
            "ui-functions",
            (100_000, 6, 400, 1_040),
            Some("functions lowered rose from 1,000 to 1,040"),
        ),
    ];
    for (name, head, want) in cases {
        let Some(out) = gate_ui(name, base, head) else {
            return;
        };
        let t = text(&out);
        assert_eq!(out.status.success(), want.is_none(), "{name}: {t}");
        let errors: Vec<&str> = t.lines().filter(|l| l.starts_with("::error")).collect();
        let want: Vec<String> = (want.iter())
            .map(|w| format!("::error title=yardstick::ui-check 24: {w}"))
            .collect();
        assert_eq!(errors, want, "{name}: {t}");
    }
}

/// ci.yml runs the job on the plan's output and the `ci` job waits for it.
#[test]
fn ci_runs_the_gate_where_the_plan_says_and_waits_for_it() {
    let ci = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml"),
    )
    .unwrap();
    for want in [
        "yardstick: ${{ steps.plan.outputs.yardstick }}",
        "if: needs.pr-plan.outputs.yardstick == 'true'",
        "bench/compile/scale/yard_gate.py --base",
        "bench/compile/stress.sh 16000 2048 \"$PWD/target/release/velt\"",
        ", pr-yardstick",
        "\"${{ needs.pr-yardstick.result }}\"",
    ] {
        assert!(ci.contains(want), "ci.yml lacks `{want}`");
    }
}

/// The `ci` job's step "every gate that ran passed" of ci.yml, as bash runs it, with each
/// `${{ needs.<job>.result }}` given by `result`; and the jobs it names.
fn gates_step(result: impl Fn(&str) -> &'static str) -> (String, Vec<String>) {
    let ci = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    let start = ci
        .find("      - name: every gate that ran passed\n        run: |\n")
        .expect("ci.yml: the ci job's step `every gate that ran passed`");
    let body: Vec<&str> = ci[start..]
        .lines()
        .skip(2)
        .take_while(|l| l.starts_with("          "))
        .map(|l| &l[10..])
        .collect();
    let mut script = body.join("\n");
    let mut jobs = vec![];
    while let Some(at) = script.find("${{ needs.") {
        let end = at + script[at..].find("}}").unwrap() + 2;
        let expr = &script[at..end];
        let job = expr
            .trim_start_matches("${{ needs.")
            .trim_end_matches(".result }}")
            .to_string();
        script = format!("{}{}{}", &script[..at], result(&job), &script[end..]);
        jobs.push(job);
    }
    (script, jobs)
}

/// The loop parses as bash, passes when every gate passed or was skipped, fails on a failed
/// one (a stray `\n` in it once made bash read a gate named `n`), and names every job the `ci`
/// job waits for.
#[test]
fn the_ci_jobs_loop_over_the_gates_runs_in_bash() {
    // On Windows the `bash` on PATH is WSL's launcher (System32\bash.exe), which GitHub's
    // runners have no Linux for: it fails. The ci.yml steps this runs run on Linux runners,
    // and so does this test.
    if cfg!(windows) {
        eprintln!("skipping on Windows: the ci.yml step runs on Linux");
        return;
    }
    let Some(bash) = ["bash"].into_iter().find(|b| {
        Command::new(b)
            .args(["-c", "true"])
            .output()
            .is_ok_and(|o| o.status.success())
    }) else {
        assert!(std::env::var_os("CI").is_none(), "no bash on this runner");
        eprintln!("skipping: no bash");
        return;
    };
    let run = |script: &str| Command::new(bash).args(["-c", script]).output().unwrap();
    let (passed, jobs) = gates_step(|j| {
        if j == "pr-golden" {
            "skipped"
        } else {
            "success"
        }
    });
    let out = run(&passed);
    assert!(out.status.success(), "{passed}\n{}", text(&out));
    let (failed, _) = gates_step(|j| {
        if j == "pr-yardstick" {
            "failure"
        } else {
            "success"
        }
    });
    let out = run(&failed);
    assert!(!out.status.success(), "{failed}");
    assert!(
        text(&out).contains("a gate failed: failure"),
        "{}",
        text(&out)
    );
    let ci = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml"),
    )
    .unwrap();
    let needs = ci
        .split("\n  ci:\n")
        .nth(1)
        .and_then(|job| job.lines().find(|l| l.trim_start().starts_with("needs: [")))
        .expect("ci.yml: the ci job's needs");
    for job in needs
        .trim()
        .trim_start_matches("needs: [")
        .trim_end_matches(']')
        .split(',')
    {
        let job = job.trim();
        assert!(
            jobs.iter().any(|j| j == job),
            "the gates loop lacks `{job}`"
        );
    }
}
