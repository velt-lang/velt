//! bench/nightly_compare.py, the table bench/nightly.sh prints and the pull request's benchmark
//! check (`pr-bench`) fails on: a benchmark more than the limit over the baseline fails, more
//! than `--warn` is marked grown and passes, the check of std is compared per code line, and a
//! benchmark the baseline lacks is new. Checked on hand-written counts files, so nothing is
//! built or run; and bench/nightly.sh's `--skip-unbuilt` with a stand-in velt and valgrind.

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
        "--regressed \"$RUNNER_TEMP/regressed.txt\"",
        "bench/nightly_recount.sh \"$RUNNER_TEMP/regressed.txt\"",
        "pr-yardstick, pr-bench]",
        "\"${{ needs.pr-bench.result }}\"",
    ] {
        assert!(ci.contains(want), "ci.yml lacks `{want}`");
    }
}

/// bench/nightly.sh with a stand-in velt (its build of `crash.velt` exits 3) and valgrind (it
/// runs the program and reports 1234 instructions), on `ok.velt` and `crash.velt`: the counts
/// file it writes and how it exited. Unix only: the script and the stand-ins are shell scripts
/// (Windows runners' `bash` is WSL's launcher).
#[cfg(unix)]
fn run_nightly(name: &str, skip_unbuilt: bool) -> Option<(Output, String)> {
    use std::os::unix::fs::PermissionsExt;
    python()?;
    let dir = std::env::temp_dir().join(format!("xtask-nightly-run-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    let std_dir = dir.join("std");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&std_dir).unwrap();
    std::fs::write(std_dir.join("a.velt"), "export const a = 1;\n").unwrap();
    let script = |file: &str, text: &str| {
        let path = bin.join(file);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    // `velt build --release --backend llvm <src> -o <exe>` and `velt check --std`.
    let velt = script(
        "velt",
        "#!/bin/sh\n\
         [ \"$1\" = build ] || exit 0\n\
         case \"$5\" in *crash.velt) code=3 ;; *) code=0 ;; esac\n\
         printf '#!/bin/sh\necho \"$TMPDIR\" >> %s\nexit %s\n' \"$TMPDIRS_SEEN\" \"$code\" > \"$7\"\n\
         chmod +x \"$7\"\n",
    );
    script(
        "valgrind",
        "#!/bin/sh\n\
         while [ \"${1#--}\" != \"$1\" ]; do shift; done\n\
         \"$@\"; code=$?\n\
         echo '==1== I   refs:      1,234' >&2\n\
         exit $code\n",
    );
    let benches = ["ok", "crash"].map(|b| {
        let path = dir.join(format!("{b}.velt"));
        std::fs::write(&path, "console.log(1);\n").unwrap();
        path.display().to_string()
    });
    let out_file = dir.join("counts.tsv");
    let mut cmd = Command::new("bash");
    cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/nightly.sh"))
        .args(["--no-node", "--velt"])
        .arg(&velt)
        .arg("--out")
        .arg(&out_file)
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
        )
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env("VELT_STD", &std_dir)
        .env("NIGHTLY_BENCHES", benches.join(" "))
        // Where each benchmark program writes the TMPDIR it was given.
        .env("TMPDIRS_SEEN", dir.join("tmpdirs"))
        .env("TMPDIR", "/shared-tmp");
    if skip_unbuilt {
        cmd.arg("--skip-unbuilt");
    }
    let out = cmd.output().unwrap();
    let counts = std::fs::read_to_string(&out_file).unwrap_or_default();
    let seen = std::fs::read_to_string(dir.join("tmpdirs")).unwrap_or_default();
    let own = dir.join("target/bench-nightly/tmp").display().to_string();
    let _ = std::fs::remove_dir_all(&dir);
    // Each program gets a temporary directory of the run's own: the pull request's check runs
    // the base and the head at once, and a benchmark using a fixed name under tmpdir()
    // (stdport/fs_tree) had one run delete the other's files.
    assert!(!seen.is_empty(), "no program ran\n{}", text(&out));
    for line in seen.lines() {
        assert_eq!(line, own, "{}", text(&out));
    }
    Some((out, counts))
}

/// The base's run (`--skip-unbuilt`) leaves out a benchmark whose program fails, as one it can't
/// build, and counts the rest: a pull request that adds a benchmark for a crash it fixes passes.
#[cfg(unix)]
#[test]
fn the_base_run_leaves_out_a_benchmark_whose_program_fails() {
    let Some((out, counts)) = run_nightly("skip", true) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(counts.contains("/ok\t1234\t"), "{counts}\n{t}");
    assert!(
        counts.contains("compile/check_all_std\t1234\t"),
        "{counts}\n{t}"
    );
    assert!(!counts.contains("crash"), "{counts}\n{t}");
    assert!(t.contains("crash: its program fails; left out"), "{t}");
}

/// The head's run (no `--skip-unbuilt`) fails on it, for its program's exit (not a missing tool).
#[cfg(unix)]
#[test]
fn the_head_run_fails_on_a_benchmark_whose_program_fails() {
    let Some((out, counts)) = run_nightly("strict", false) else {
        return;
    };
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    // Python before 3.15 puts the command in quotes.
    assert!(
        t.contains("_crash']' returned non-zero exit status 3")
            || t.contains("_crash'] returned non-zero exit status 3"),
        "{t}"
    );
    // It stops there: the benchmarks after it and the check of std are not counted.
    assert!(!counts.contains("compile/check_all_std"), "{counts}\n{t}");
}

/// bench/nightly_recount.sh after a first count where `hot_loop` grew from 1000 to 1100
/// instructions, with a stand-in velt and a valgrind that reports 1000 instructions for the base's
/// programs and `head_count` for the head's: the base's and the head's counts files afterwards,
/// and the script's output.
#[cfg(unix)]
fn recount(name: &str, head_count: u64) -> Option<(Output, String, String)> {
    use std::os::unix::fs::PermissionsExt;
    python()?;
    let dir = std::env::temp_dir().join(format!(
        "xtask-nightly-recount-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    let std_dir = dir.join("std");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&std_dir).unwrap();
    std::fs::write(std_dir.join("a.velt"), "export const a = 1;\n").unwrap();
    let script = |file: &str, text: &str| {
        let path = bin.join(file);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let velt = script(
        "velt",
        "#!/bin/sh\n\
         [ \"$1\" = build ] || exit 0\n\
         printf '#!/bin/sh\\nexit 0\\n' > \"$7\"\n\
         chmod +x \"$7\"\n",
    );
    script(
        "valgrind",
        "#!/bin/sh\n\
         while [ \"${1#--}\" != \"$1\" ]; do shift; done\n\
         case \"$1\" in */head/*) n=$HEAD_COUNT ;; *) n=1000 ;; esac\n\
         \"$@\"; code=$?\n\
         echo \"==1== I   refs:      $n\" >&2\n\
         exit $code\n",
    );
    let regressed = dir.join("regressed.txt");
    std::fs::write(&regressed, "hot_loop\n").unwrap();
    let base = dir.join("base.tsv");
    let head = dir.join("head.tsv");
    std::fs::write(&base, "hot_loop\t1000\t5\nfib\t500\t3\n").unwrap();
    std::fs::write(&head, "hot_loop\t1100\t5\nfib\t502\t3\n").unwrap();
    let out = Command::new("bash")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/nightly_recount.sh"))
        .arg(&regressed)
        .arg(&base)
        .arg(&head)
        .arg(&velt)
        .arg(&std_dir)
        .arg(&velt)
        .arg(&std_dir)
        .arg(dir.join("again"))
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
        )
        .env("HEAD_COUNT", head_count.to_string())
        .output()
        .unwrap();
    let base = std::fs::read_to_string(&base).unwrap();
    let head = std::fs::read_to_string(&head).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    Some((out, base, head))
}

/// A growth that a second count doesn't show was the program's own variance: the head's row keeps
/// the fewest instructions, and the comparison passes. Rows not over the limit stay as they were.
#[cfg(unix)]
#[test]
fn a_growth_the_second_count_does_not_show_passes() {
    let Some((out, base, head)) = recount("variance", 1000) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert_eq!(base, "hot_loop\t1000\t5\nfib\t500\t3\n", "{t}");
    assert!(head.starts_with("hot_loop\t1000\t"), "{head}\n{t}");
    assert!(head.ends_with("fib\t502\t3\n"), "{head}\n{t}");
    let Some(cmp) = compare("variance-cmp", &base, &head, "0.5") else {
        return;
    };
    assert!(cmp.status.success(), "{}", text(&cmp));
}

/// A growth the head's code makes shows in the second count too, and still fails.
#[cfg(unix)]
#[test]
fn a_growth_the_second_count_shows_still_fails() {
    let Some((out, base, head)) = recount("growth", 1100) else {
        return;
    };
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(head.starts_with("hot_loop\t1100\t"), "{head}\n{t}");
    let Some(cmp) = compare("growth-cmp", &base, &head, "0.5") else {
        return;
    };
    assert!(!cmp.status.success(), "{}", text(&cmp));
}

/// `--regressed FILE` gets the names of the benchmarks over the limit, for the second count.
#[test]
fn the_comparison_names_the_benchmarks_over_the_limit() {
    let Some(python) = python() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("xtask-nightly-regressed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("base.tsv"), BASE).unwrap();
    std::fs::write(
        dir.join("new.tsv"),
        "hot_loop\t104000000\t10\nasync/root_yields\t200000000\t20\n\
         compile/check_all_std\t1000000000\t900\t100000\n",
    )
    .unwrap();
    std::fs::write(dir.join("node.tsv"), "").unwrap();
    let out = Command::new(python)
        .arg("-I")
        .arg(script())
        .arg(dir.join("new.tsv"))
        .arg(dir.join("base.tsv"))
        .arg("3")
        .arg(dir.join("node.tsv"))
        .arg("0.5")
        .arg(dir.join("regressed.txt"))
        .output()
        .unwrap();
    let regressed = std::fs::read_to_string(dir.join("regressed.txt")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "{}", text(&out));
    assert_eq!(regressed, "hot_loop\n", "{}", text(&out));
}
