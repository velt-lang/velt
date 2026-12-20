//! bench/compile/scale/yard_bisect.py, the bisect of a yardstick row the nightly's failure issue
//! points to: it names each commit between the last green run and the failing one that grew the
//! row past the threshold, and measures only the halves that grew. Checked on a throwaway git
//! history with the rows given (`--values`), so neither velt nor valgrind runs.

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

/// A history of one commit per row (`c0` ... `cN`, the first the last green run's), the
/// script run on it from `c0` to the last with those rows, and the hashes.
fn bisect(name: &str, rows: &[f64], extra: &[&str]) -> Option<(Output, Vec<String>)> {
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

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The commits the report names as culprits, by the first 10 characters of their hashes.
fn culprits(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("| ") && !l.starts_with("| commit"))
        .map(|l| l[2..12].to_string())
        .collect()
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
    let Some((out, shas)) = bisect("two", &rows, &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(
        culprits(&out),
        vec![shas[3][..10].to_string(), shas[11][..10].to_string()],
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
    // Not every commit: the halves that didn't grow are left alone.
    let measured: usize = t
        .lines()
        .find_map(|l| {
            l.strip_prefix("Measured ")
                .and_then(|r| r.split(' ').next())
        })
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no count of the commits measured: {t}"));
    assert!(measured < 14, "measured {measured} of 17 commits: {t}");
}

#[test]
fn a_growth_under_the_threshold_names_no_commit() {
    let Some((out, _)) = bisect("none", &[100.0, 100.2, 100.3, 100.4], &[]) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(culprits(&out).is_empty(), "{t}");
    assert!(t.contains("none: "), "{t}");
    // A threshold of 0.05% names all three (+0.2%, +0.1%, +0.1%).
    let Some((out, shas)) = bisect(
        "low",
        &[100.0, 100.2, 100.3, 100.4],
        &["--threshold", "0.05"],
    ) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(
        culprits(&out),
        shas[1..]
            .iter()
            .map(|s| s[..10].to_string())
            .collect::<Vec<_>>(),
        "{t}"
    );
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
