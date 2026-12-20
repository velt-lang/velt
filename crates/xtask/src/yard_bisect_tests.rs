//! bench/compile/scale/yard_bisect.py, the bisect of a yardstick row the nightly's failure issue
//! points to: it names each commit between the last green run and the failing one that grew the
//! row past the threshold, measuring only the halves that grew; skips the commits that don't
//! build; reports a growth spread over many commits as creep; and judges the peak memory by its
//! runs' spread. Checked on a throwaway git history with the rows given (`--values`), so neither
//! velt nor valgrind runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/compile/scale/yard_bisect.py")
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

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A history of one commit per row (`c0` ... `cN`, the first the last green run's; each row
/// the JSON of its value: a number, a list of runs, or `null` for a commit that doesn't
/// build), the script run on it from `c0` to the last with those rows, and the hashes.
fn bisect(name: &str, rows: &[String], extra: &[&str]) -> Option<(Output, Vec<String>)> {
    let Some(python) = python() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no Python 3 on this runner for bench/compile/scale/yard_bisect.py"
        );
        eprintln!("skipping: no Python 3");
        return None;
    };
    let dir = std::env::temp_dir().join(format!("xtask-yard-bisect-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    let mut shas = Vec::new();
    let mut values = Vec::new();
    for (i, v) in rows.iter().enumerate() {
        git(
            &repo,
            &[
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                &format!("c{i}: a change"),
            ],
        );
        let sha = git(&repo, &["rev-parse", "HEAD"]);
        // A prefix of the hash, as a hand-written file has them.
        values.push(format!("\"{}\": {v}", &sha[..12]));
        shas.push(sha);
    }
    let file = dir.join("values.json");
    std::fs::write(&file, format!("{{{}}}", values.join(", "))).unwrap();
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .arg(&shas[0])
        .arg(shas.last().unwrap())
        .arg("--repo")
        .arg(&repo)
        .arg("--values")
        .arg(&file)
        .args(extra)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Some((out, shas))
}

/// Rows of numbers.
fn numbers(rows: &[f64]) -> Vec<String> {
    rows.iter().map(|v| format!("{v}")).collect()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The first column of the culprits' table: a commit's first 10 characters, or a range.
fn culprits(out: &Output) -> Vec<String> {
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    stdout
        .lines()
        .skip_while(|l| !l.starts_with("Commits that grew"))
        .take_while(|l| !l.starts_with("Creep") && !l.starts_with("Measured"))
        .filter(|l| l.starts_with("| ") && !l.starts_with("| commit"))
        .map(|l| l[2..].split(" |").next().unwrap().to_string())
        .collect()
}

/// How many commits the run measured.
fn measured(t: &str) -> usize {
    t.lines()
        .find_map(|l| {
            l.strip_prefix("Measured ")
                .and_then(|r| r.split(' ').next())
        })
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no count of the commits measured: {t}"))
}

fn short(sha: &str) -> String {
    sha[..10].to_string()
}

#[test]
fn names_each_commit_that_grew_the_row_and_measures_only_the_halves_that_grew() {
    // 16 commits after the green one: c3 grows the row 2%, c11 1%, c14 0.1% (under the bar).
    let mut rows = vec![100_000.0; 17];
    for (i, r) in rows.iter_mut().enumerate() {
        if i >= 3 {
            *r = 102_000.0;
        }
        if i >= 11 {
            *r = 103_020.0;
        }
        if i >= 14 {
            *r = 103_123.0;
        }
    }
    let Some((out, shas)) = bisect("two", &numbers(&rows), &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(
        culprits(&out),
        vec![short(&shas[3]), short(&shas[11])],
        "{t}"
    );
    assert!(
        t.contains("| c3: a change | 100,000.0 | 102,000.0 | +2.00% |"),
        "{t}"
    );
    assert!(
        t.contains("| c11: a change | 102,000.0 | 103,020.0 | +1.00% |"),
        "{t}"
    );
    assert!(!t.contains("Creep"), "{t}");
    // The halving: c0, c16, c8, c4, c2, c3, c12, c10, c11; a scan that splits off one commit
    // at a time would measure more.
    assert_eq!(measured(&t), 9, "{t}");
}

#[test]
fn a_growth_under_the_threshold_names_no_commit() {
    let rows = numbers(&[100.0, 100.2, 100.3, 100.4]);
    let Some((out, _)) = bisect("none", &rows, &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(culprits(&out).is_empty(), "{t}");
    // A threshold of 0.05% names all three (+0.2%, +0.1%, +0.1%).
    let Some((out, shas)) = bisect("low", &rows, &["--threshold", "0.05"]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(
        culprits(&out),
        shas[1..].iter().map(|s| short(s)).collect::<Vec<_>>(),
        "{t}"
    );
}

#[test]
fn a_commit_that_does_not_build_is_skipped_and_its_neighbour_measured() {
    // c8, the first middle, doesn't build: c9 is measured instead, and c11's step is found.
    let mut rows = numbers(&[100.0; 17]);
    for r in rows.iter_mut().skip(11) {
        *r = "102".into();
    }
    rows[8] = "null".into();
    let Some((out, shas)) = bisect("skip", &rows, &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(culprits(&out), vec![short(&shas[11])], "{t}");
    assert!(
        t.contains("(1 skipped: they don't build or measure)"),
        "{t}"
    );
    assert!(
        t.contains(&format!("- {}: skipped", short(&shas[8]))),
        "{t}"
    );
    assert!(t.contains(&format!("- {}: 100.0", short(&shas[9]))), "{t}");
}

#[test]
fn a_growth_inside_commits_that_do_not_build_names_their_run() {
    // c1 and c2 don't build and the row grew by c3: one of c1..c3.
    let rows: Vec<String> = ["100", "null", "null", "102", "102"]
        .map(String::from)
        .to_vec();
    let Some((out, shas)) = bisect("skip-run", &rows, &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(
        culprits(&out),
        vec![format!("{}..{}", short(&shas[1]), short(&shas[3]))],
        "{t}"
    );
    assert!(t.contains("one of these 3"), "{t}");
}

#[test]
fn an_end_that_does_not_build_stops_the_run_with_a_message() {
    let rows: Vec<String> = ["null", "100", "102"].map(String::from).to_vec();
    let Some((out, shas)) = bisect("good-broken", &rows, &[]) else {
        return;
    };
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains(&format!(
            "GOOD {} doesn't build or measure",
            short(&shas[0])
        )),
        "{t}"
    );
    assert!(!t.contains("Traceback"), "{t}");
}

#[test]
fn a_growth_spread_over_many_commits_is_reported_as_creep() {
    // +0.3% at every commit: +4.9% over the range, and no commit over the threshold.
    let rows: Vec<f64> = (0..17).map(|i| 100_000.0 * 1.003f64.powi(i)).collect();
    let Some((out, shas)) = bisect("creep", &numbers(&rows), &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(culprits(&out).is_empty(), "{t}");
    assert!(
        t.contains(&format!(
            "Creep: {}..{} grew it +4.9",
            short(&shas[0]),
            short(&shas[16])
        )),
        "{t}"
    );
    // Each commit's step, one run.
    assert_eq!(t.matches("Creep: ").count(), 1, "{t}");
    for (i, sha) in shas.iter().enumerate().skip(1) {
        assert!(
            t.contains(&format!("| {} | c{i}: a change |", short(sha))),
            "{t}"
        );
    }
    assert_eq!(t.matches("| +0.30% |").count(), 16, "{t}");
}

#[test]
fn the_peak_memory_counts_a_step_past_its_runs_spread() {
    // Three runs per commit. Medians that move up to 1.5% within runs that overlap: no step; c6's
    // runs all 5% over c5's: a step.
    let rows: Vec<String> = [
        "[1000, 1020, 990]",
        "[1015, 995, 1025]",
        "[1000, 1010, 985]",
        "[1012, 998, 1020]",
        "[1003, 990, 1018]",
        "[1015, 1030, 1005]",
        "[1075, 1090, 1080]",
        "[1080, 1070, 1095]",
        "[1085, 1078, 1092]",
    ]
    .map(String::from)
    .to_vec();
    let Some((out, shas)) = bisect("peak", &rows, &["--metric", "peak_mb"]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(culprits(&out), vec![short(&shas[6])], "{t}");
    assert!(t.contains("Commits that grew it more than 2%"), "{t}");
    // Without c6's jump, the medians' moves name nothing.
    let quiet: Vec<String> = rows[..6].to_vec();
    let Some((out, _)) = bisect("peak-quiet", &quiet, &["--metric", "peak_mb"]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(culprits(&out).is_empty(), "{t}");
    assert!(!t.contains("Creep"), "{t}");
}

#[test]
fn a_commit_without_a_value_stops_the_run() {
    let Some(python) = python() else { return };
    let dir =
        std::env::temp_dir().join(format!("xtask-yard-bisect-{}-missing", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "c0"]);
    let good = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "c1"]);
    let bad = git(&repo, &["rev-parse", "HEAD"]);
    let file = dir.join("values.json");
    std::fs::write(&file, format!("{{\"{good}\": 1}}")).unwrap();
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .args([&good, &bad, "--repo"])
        .arg(&repo)
        .arg("--values")
        .arg(&file)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains(&format!("no value for {bad}")), "{t}");
}
