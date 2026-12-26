//! bench/compile/scale/growth.py, which every merge runs: a line added to a large program may not
//! cost `velt check` more than one added to a small program. Judged on saved measurements
//! (`--values`), so neither velt nor valgrind runs.

use std::path::Path;
use std::process::{Command, Output};

/// A Python 3 to run the script with: `python3`, or `python` on Windows runners.
fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        Command::new(p)
            .args(["-I", "-c", "import sys; assert sys.version_info >= (3, 8)"])
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

/// The script on `points`, `[lines, instructions]` each.
fn growth(name: &str, points: &str) -> Option<Output> {
    let Some(python) = python() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no Python 3 on this runner for bench/compile/scale/growth.py"
        );
        eprintln!("skipping: no Python 3");
        return None;
    };
    let file = std::env::temp_dir().join(format!("xtask-growth-{}-{name}", std::process::id()));
    std::fs::write(&file, points).unwrap();
    let out = Command::new(python)
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/compile/scale/growth.py"))
        .arg("--values")
        .arg(&file)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&file);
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
fn a_check_whose_lines_cost_the_same_at_every_size_passes() {
    // Measured with #7533, which looks for the program's `[Symbol.toStringTag]` once.
    let points = "[[4811, 2562000000], [14755, 4614000000], [24699, 6608000000]]";
    let Some(out) = growth("linear", points) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("0.972 times"), "{t}");
}

#[test]
fn a_walk_of_the_program_for_each_function_fails() {
    // The same with 6,000 instructions a line for each thousand lines there are: the cost per line
    // of all the lines falls at first, as that of the linear one does.
    let of = |n: u64| 1_550_000_000 + 200_000 * n + 6 * n * n;
    let points: Vec<String> = [4811u64, 14755, 24699]
        .iter()
        .map(|&n| format!("[{n}, {}]", of(n)))
        .collect();
    assert!(of(14755) / 14755 < of(4811) / 4811);
    let Some(out) = growth("square", &format!("[{}]", points.join(", "))) else {
        return;
    };
    let t = text(&out);
    assert_eq!(out.status.code(), Some(1), "{t}");
    assert!(t.contains("grows faster than the program"), "{t}");
}

#[test]
fn a_measurement_that_says_nothing_fails() {
    for (name, points) in [
        ("two", "[[1000, 1000000], [2000, 2000000]]"),
        (
            "same",
            "[[1000, 1000000], [1000, 1000000], [2000, 2000000]]",
        ),
        (
            "flat",
            "[[1000, 1000000], [2000, 1000000], [3000, 1000000]]",
        ),
    ] {
        let Some(out) = growth(name, points) else {
            return;
        };
        assert_eq!(out.status.code(), Some(1), "{name}: {}", text(&out));
    }
}
