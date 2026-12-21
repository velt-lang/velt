//! scripts/golden-units-failures.py, which reads the logs of the nightly's failed `golden-units`
//! shards and names the goldens that failed, one issue each (`golden-units-report` in
//! .github/workflows/nightly.yml). Checked on hand-written logs, so nothing is built or run.

use std::path::{Path, PathBuf};
use std::process::Command;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/golden-units-failures.py")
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

/// The script's lines on the given logs (file name, text), each as (golden, shard, excerpt).
fn failures(name: &str, logs: &[(&str, &str)]) -> Option<Vec<(Option<String>, String, String)>> {
    let Some(python) = python() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no Python 3 on this runner for scripts/golden-units-failures.py"
        );
        eprintln!("skipping: no Python 3");
        return None;
    };
    let dir =
        std::env::temp_dir().join(format!("xtask-units-report-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in logs {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .arg(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(stdout.lines().map(row).collect())
}

/// One line of the script's, `{"golden": <string or null>, "shard": "...", "excerpt": "..."}`
/// as Python's json.dumps writes it (ASCII, `\n`, `\"`, `\\` and `\uXXXX` escapes).
fn row(line: &str) -> (Option<String>, String, String) {
    let mut rest = line
        .strip_prefix("{\"golden\": ")
        .unwrap_or_else(|| panic!("not a row: {line}"));
    let golden = if let Some(r) = rest.strip_prefix("null") {
        rest = r;
        None
    } else {
        let (s, r) = string(rest);
        rest = r;
        Some(s)
    };
    let (shard, r) = string(rest.strip_prefix(", \"shard\": ").unwrap());
    let (excerpt, r) = string(r.strip_prefix(", \"excerpt\": ").unwrap());
    assert_eq!(r, "}", "{line}");
    (golden, shard, excerpt)
}

/// The JSON string at the start of `s`, and what follows it.
fn string(s: &str) -> (String, &str) {
    let mut chars = s.strip_prefix('"').unwrap().char_indices();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return (out, &s[i + 2..]),
            '\\' => match chars.next().unwrap().1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'u' => {
                    let hex: String = (0..4).map(|_| chars.next().unwrap().1).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).unwrap()).unwrap());
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    panic!("unterminated string: {s}")
}

/// A shard's log as `cargo test --test golden` prints it when goldens fail: the reports of
/// known failures on stdout, then the harness's panic with one failure after another.
const SHARD_LOG: &str = "\
running 1 test
test golden ... FAILED

failures:

---- golden stdout ----
golden: tests/golden/lang/known.velt fails, known (#12): exit 1
golden: 120 files, 3 failures, 0 failures in pending milestones and 1 known (VELT_GOLDEN_STRICT=1 to fail on them)

thread 'golden' panicked at crates/veltc/tests/golden.rs:245:9:

tests/golden/lang/a.velt [debug]: exit 1 (want 0)
--- want ---
ok
--- got ---
tests/golden/lang/a.velt:3:5: error: no method `x`

tests/golden/lang/b.velt passes: take it off golden_known_failing.txt (#56)

tests/golden/lang/a.velt [release]: the build failed
--- stderr ---
boom

note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    golden

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out
";

#[test]
fn each_failed_golden_is_named_once_with_its_failures() {
    let Some(rows) = failures("named", &[("units-3of8.log", SHARD_LOG)]) else {
        return;
    };
    assert_eq!(rows.len(), 2, "{rows:?}");
    let (golden, shard, excerpt) = &rows[0];
    assert_eq!(golden.as_deref(), Some("tests/golden/lang/a.velt"));
    assert_eq!(shard, "3/8");
    assert_eq!(
        excerpt,
        "tests/golden/lang/a.velt [debug]: exit 1 (want 0)\n--- want ---\nok\n--- got ---\n\
         tests/golden/lang/a.velt:3:5: error: no method `x`\n\
         tests/golden/lang/a.velt [release]: the build failed\n--- stderr ---\nboom"
    );
    assert_eq!(rows[1].0.as_deref(), Some("tests/golden/lang/b.velt"));
    assert_eq!(
        rows[1].2,
        "tests/golden/lang/b.velt passes: take it off golden_known_failing.txt (#56)"
    );
    // A known failure's report names a golden that did not fail the run.
    assert!(!rows
        .iter()
        .any(|r| r.0.as_deref() == Some("tests/golden/lang/known.velt")));
}

#[test]
fn a_failed_log_naming_no_golden_is_reported_whole() {
    let log =
        "error[E0425]: cannot find value `x` in this scope\nerror: could not compile `veltc`\n";
    let Some(rows) = failures(
        "unnamed",
        &[
            ("units-one-context.log", log),
            ("units-1of8.log", SHARD_LOG),
        ],
    ) else {
        return;
    };
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[0].1, "1/8");
    let (golden, shard, excerpt) = &rows[2];
    assert_eq!(*golden, None);
    assert_eq!(shard, "one context");
    assert!(excerpt.contains("could not compile `veltc`"), "{excerpt}");
}

#[test]
fn an_excerpt_stops_at_forty_lines() {
    let mut log = String::from("tests/golden/std/long.velt [debug]: exit 1 (want 0)\n");
    for i in 0..100 {
        log.push_str(&format!("line {i}\n"));
    }
    let Some(rows) = failures("long", &[("units-8of8.log", &log)]) else {
        return;
    };
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].2.lines().count(), 40);
}
