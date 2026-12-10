//! `velt dev`'s counters (`VELT_RC_STATS=1`) at the end of a program: an explicit
//! `process.exit` prints the counts line after the note that they are no leak verdict, as a run
//! that returns from `main` prints it once. The JIT's host owns those counters, and std ends the
//! process through the C library's exit, which the host resolves to a report first (veltc
//! `dev/exit.rs`).

use std::path::Path;

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

/// The note std/prelude/process.velt writes at `process.exit` with the counters on.
const EXIT_NOTE: &str = "rc stats: the program called process.exit: no leak verdict";

/// `src` as `name.velt` under `velt dev --host` with the counters on: exit code and output
/// (stdout, then stderr).
fn dev_counted(dir: &Path, name: &str, src: &str) -> (Option<i32>, String) {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    // `--host`: the program alone, without the supervisor that waits for changes after it.
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .args(["dev", "--host"])
        .arg(&file)
        .current_dir(dir)
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    (o.status.code(), out)
}

/// The lines of `out` that are the counters' report.
fn counts(out: &str) -> Vec<&str> {
    out.lines()
        .filter(|l| l.starts_with("rc stats: retain="))
        .collect()
}

#[test]
fn dev_reports_the_counts_at_process_exit() {
    // The counters exist in a debug `velt` only (velt_rt `str/stats.rs`).
    if !cfg!(debug_assertions) {
        return;
    }
    runtime_support::build_native_runtime(Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    let programs = [
        (
            "sync_exit",
            "const kept = [1, 2, 3];\nconsole.log(\"before\");\nprocess.exit(3);\n",
            3,
            "before\n",
        ),
        (
            "timer_exit",
            "async function main() {\n  await Promise.resolve(1);\n  \
             setTimeout(() => {\n    console.log(\"t\");\n    process.exit(5);\n  }, 1);\n}\n",
            5,
            "t\n",
        ),
    ];
    for (name, src, code, printed) in programs {
        let (got, out) = dev_counted(dir.path(), name, src);
        let lines: Vec<&str> = out.lines().collect();
        let note = lines.iter().position(|l| *l == EXIT_NOTE);
        let report = note.and_then(|i| lines.get(i + 1));
        assert!(
            got == Some(code)
                && out.starts_with(printed)
                && report.is_some_and(|l| l.starts_with("rc stats: retain="))
                && counts(&out).len() == 1,
            "{name}: exit {got:?}\n{out}"
        );
    }
    // A run that returns from `main` reports once, at its end, and not again at velt's own exit.
    let (got, out) = dev_counted(dir.path(), "returns", "console.log(\"x\");\n");
    assert!(
        got == Some(0)
            && out.starts_with("x\n")
            && counts(&out).len() == 1
            && !out.contains(EXIT_NOTE),
        "returns: exit {got:?}\n{out}"
    );
}
