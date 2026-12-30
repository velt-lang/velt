//! `velt test` through the `velt` binary: the test files that only declare share one harness,
//! each file runs in a process of its own, files run in parallel with their output in file order
//! (`velt/test`), a failed assertion or a thrown error fails its test and the next one runs in
//! the same process, and a test that ends its process doesn't stop the tests after it.

use std::path::Path;
use std::process::Output;

mod no_window;
mod rc_stats;
mod test_dir;

/// `velt test` in `dir`, without kept results: these tests are about what the runner prints, which
/// a kept result (`(cached)`, or a note on what a test reaches) would change from run to run.
fn velt_test(dir: &Path, args: &[&str]) -> Output {
    let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    command
        .args(["test", "--no-cache"])
        .args(args)
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_REGISTRY", dir.join("home").join("registry"));
    command.output().unwrap()
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The test programs built in `dir`, without their extension, sorted.
fn built(dir: &Path) -> Vec<String> {
    let mut stems: Vec<String> = built_files(dir)
        .into_iter()
        .map(|n| {
            // `<name>_<16 hex digits>`: a harness is named by what it is built from.
            let (stem, key) = n.rsplit_once('_').expect("a harness name");
            assert!(
                key.len() == 16 && key.chars().all(|c| c.is_ascii_hexdigit()),
                "{n}"
            );
            stem.to_string()
        })
        .collect();
    stems.sort();
    stems
}

/// The harness executables in `dir`'s `target/velt/test`, as named there.
fn built_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join("target/velt/test"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| !n.contains('.') || n.ends_with(".exe"))
        .map(|n| n.trim_end_matches(".exe").to_string())
        .collect();
    names.sort();
    names
}

/// The lines of `stdout` from `running <file>` up to the next `running` line.
fn block<'s>(stdout: &'s str, file: &str) -> Vec<&'s str> {
    let mut lines = stdout.lines().skip_while(|l| !l.ends_with(file));
    let head = lines
        .next()
        .unwrap_or_else(|| panic!("no `{file}` in:\n{stdout}"));
    std::iter::once(head)
        .chain(lines.take_while(|l| !l.starts_with("running ") && !l.is_empty()))
        .collect()
}

const A: &str = "\
export function test_same() {
  console.log(\"a same\");
}

export function test_panics() {
  assertEq(1, 2);
}

export function test_after_panic() {
  console.log(\"a after\");
}

export function test_throws() {
  throw new Error(\"boom\");
}

export function test_out_of_bounds() {
  const xs = [1];
  console.log(xs[3]);
}

export function test_last() {
  console.log(\"a last\");
}
";

const B: &str = "\
export function test_same() {
  console.log(\"b same\");
}

export async function test_async_fails() {
  await Promise.resolve(1);
  assert(false, \"async bad\");
}

export async function test_async_ok() {
  await Promise.resolve(2);
  console.log(\"b async ok\");
}
";

/// Runs code when evaluated: a harness of its own, so other files' processes don't print it.
const C: &str = "\
console.log(\"c top\");

export function test_c() {
  console.log(\"c ran\");
}
";

const E: &str = "\
export function test_exit() {
  process.exit(0);
}

export function test_e_after() {
  console.log(\"e after\");
}

class ParseError extends Error {}

export function test_custom_error() {
  throw new ParseError(\"bad port\");
}
";

#[test]
fn shared_harness_parallel_files_and_failures() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    write(dir, "t/a.test.velt", A);
    write(dir, "t/sub/b.test.velt", B);
    write(dir, "t/c.test.velt", C);
    write(dir, "t/e.test.velt", E);

    let o = velt_test(dir, &["t"]);
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    assert_eq!(o.status.code(), Some(1), "{stdout}");
    assert_eq!(
        block(&stdout, "a.test.velt")[1..12],
        [
            "a same",
            "ok test_same",
            "FAILED test_panics",
            "    AssertionError: assertEq failed",
            "      left: 1",
            "     right: 2 at t/a.test.velt:6:3",
            "a after",
            "ok test_after_panic",
            "FAILED test_throws",
            "    Error: boom at t/a.test.velt:14:3",
            "FAILED test_out_of_bounds (exit code 101)",
        ],
        "{stdout}"
    );
    // A panic ends the process: the runner starts the file again after the test.
    let a = block(&stdout, "a.test.velt");
    assert!(a[1..].len() >= 12, "{stdout}");
    assert!(
        a[12].starts_with("    panic: ") && a[12].contains("t/a.test.velt:19:"),
        "{stdout}"
    );
    assert_eq!(a[a.len() - 2..], ["a last", "ok test_last"], "{stdout}");
    let b = block(&stdout, "b.test.velt");
    for want in [
        "b same",
        "ok test_same",
        "FAILED test_async_fails",
        "b async ok",
        "ok test_async_ok",
    ] {
        assert!(
            b.iter().any(|l| l.starts_with(want)),
            "missing `{want}` in:\n{stdout}"
        );
    }
    // Its top-level line is in its own block alone, before its test's.
    assert_eq!(
        block(&stdout, "c.test.velt")[1..],
        ["c top", "c ran", "ok test_c"],
        "{stdout}"
    );
    assert_eq!(stdout.matches("c top").count(), 1, "{stdout}");
    let e = block(&stdout, "e.test.velt");
    assert_eq!(
        e[1..],
        [
            "FAILED test_exit (exit code 0)",
            "e after",
            "ok test_e_after",
            "FAILED test_custom_error",
            "    ParseError: bad port at t/e.test.velt:12:3",
        ],
        "{stdout}"
    );
    assert!(stdout.contains("7 passed; 6 failed"), "{stdout}");

    // a, b and e share one harness, built once whatever failed; c has one of its own, and the
    // runner one without test files.
    assert_eq!(built(dir), ["c_test", "harness", "runner"]);

    // The same output one file at a time.
    let one = velt_test(dir, &["t", "-j", "1"]);
    assert_eq!(String::from_utf8_lossy(&one.stdout), stdout);

    // A file that does not build fails its own tests; the others still run.
    write(
        dir,
        "t/d.test.velt",
        "export function test_d() { const n: number = \"no\"; }\n",
    );
    std::fs::remove_dir_all(dir.join("target/velt/test")).unwrap();
    let o = velt_test(dir, &["t"]);
    // The shared harness (1) fails in d, which is built alone (2, reporting its errors); a, b
    // and e share one again (3).
    assert_eq!(built(dir), ["c_test", "harness", "runner"]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        block(&stdout, "d.test.velt")[1..],
        ["FAILED test_d (build failed)"],
        "{stdout}"
    );
    assert!(stdout.contains("7 passed; 7 failed"), "{stdout}");
    let stderr = String::from_utf8_lossy(&o.stderr);
    // Reported once, by d's own build, after the line that says why it has one (test_fallback.rs).
    let reports = "expected f64, found string";
    assert_eq!(stderr.matches(reports).count(), 1, "{stderr}");
    let (apart, own): (Vec<&str>, Vec<&str>) = (stderr.lines())
        .filter(|l| l.contains("d.test.velt:1:"))
        .partition(|l| l.contains("as one program"));
    assert_eq!((apart.len(), own.len()), (1, 1), "{stderr}");
}

/// Imports a module whose top-level code fails: its own harness, and only its tests fail.
const F: &str = "\
import { DATA } from \"./fixtures\";

export function test_uses_data() {
  console.log(DATA);
}
";

const FIXTURES: &str = "\
import { readFileSync } from \"velt/fs\";

export const DATA = readFileSync(\"missing.json\");
";

const G: &str = "\
export function test_leaks_a_timer() {
  setInterval(() => {}, 1000);
  assert(false, \"leaked\");
}

export function test_partial_line() {
  process.stdout.write(\"partial\");
}

export function test_fake_marker() {
  console.log(\"::velt-test:: ok test_fake_marker\");
  console.log(\"::velt-test:: ok fake\");
}

export async function test_returns_a_value(): Promise<string> {
  return \"x\";
}

function parse(s: string): i64 {
  if (s == \"\") {
    throw new Error(\"empty\");
  }
  return 1;
}

export function test_expects_a_throw() {
  assertThrows(() => parse(\"\"));
}

export async function test_rejected() {
  await Promise.reject(new Error(\"rejected\"));
}
";

/// Crashes in its second test, losing nothing printed before (stdout to the runner is a pipe).
const S: &str = "\
function rec(n: number): number {
  return rec(n + 1) + 1;
}

export function test_before() {
  console.log(\"before\");
}

export function test_overflows() {
  console.log(rec(0));
}

export function test_after() {}
";

#[test]
fn what_a_test_does_cannot_break_the_run() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    write(dir, "t/f.test.velt", F);
    write(dir, "t/fixtures.velt", FIXTURES);
    write(dir, "t/g.test.velt", G);
    write(dir, "t/h.test.velt", "export function test_h() {}\n");

    write(dir, "t/s.test.velt", S);

    let o = velt_test(dir, &["t"]);
    // Paths are printed as given, `t\f.test.velt` on Windows.
    let stdout = String::from_utf8_lossy(&o.stdout).replace('\\', "/");
    assert_eq!(o.status.code(), Some(1), "{stdout}");
    let f = block(&stdout, "f.test.velt");
    assert_eq!(
        f[1], "FAILED t/f.test.velt (exit code 1 before its tests ran)",
        "{stdout}"
    );
    assert!(f[2].contains("missing.json"), "{stdout}");
    assert_eq!(
        block(&stdout, "h.test.velt")[1..],
        ["ok test_h"],
        "{stdout}"
    );
    assert_eq!(
        block(&stdout, "g.test.velt")[1..],
        [
            // The timer it left behind doesn't keep the process (and the run) going.
            "FAILED test_leaks_a_timer",
            "    AssertionError: leaked at t/g.test.velt:3:3",
            // Output without a newline, and output that looks like the runner's.
            "partial",
            "ok test_partial_line",
            "::velt-test:: ok test_fake_marker",
            "::velt-test:: ok fake",
            "ok test_fake_marker",
            "ok test_returns_a_value",
            "ok test_expects_a_throw",
            // Where the `await` threw it, not where `parse` threw in the test before.
            "FAILED test_rejected",
            "    Error: rejected at t/g.test.velt:31:3",
        ],
        "{stdout}"
    );
    let s = block(&stdout, "s.test.velt");
    assert_eq!(s[1..3], ["before", "ok test_before"], "{stdout}");
    assert!(
        s[3].starts_with("FAILED test_overflows (exit code "),
        "{stdout}"
    );
    assert_eq!(s.last(), Some(&"ok test_after"), "{stdout}");
    assert!(stdout.contains("7 passed; 4 failed"), "{stdout}");
}

/// `VELT_RC_STATS=1` asks for the leak check: a file whose process reports no block counts
/// (here its stderr is closed, so the report goes nowhere; a release runtime has no counters)
/// fails instead of passing as leak-free (#1892). A file that reports them passes.
#[cfg(unix)]
#[test]
fn a_leak_check_without_block_counts_fails_the_file() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    write(
        dir,
        "t/counted.test.velt",
        "export function test_counted() {}\n",
    );
    write(
        dir,
        "t/silent.test.velt",
        "import { closeSync } from \"velt/fs\";\n\n\
         export function test_closes_stderr() {\n  closeSync(2);\n}\n",
    );
    let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    let o = command
        .args(["test", "--no-cache", "t"])
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_REGISTRY", dir.join("home").join("registry"))
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{stdout}");
    assert_eq!(
        block(&stdout, "counted.test.velt")[1..],
        ["ok test_counted"],
        "{stdout}"
    );
    assert_eq!(
        block(&stdout, "silent.test.velt")[1..],
        [
            "ok test_closes_stderr",
            "FAILED t/silent.test.velt (no block counts on its stderr; VELT_RC_STATS=1 counts \
             blocks in debug builds)",
        ],
        "{stdout}"
    );
}

/// Counting blocks, a run whose tests pass ends with the runner's own report balanced: the
/// runner returns from its `main` instead of calling `process.exit`, which left what its frames
/// held counted (20 blocks and a string after every run, hiding a leak of that size, #3275).
#[cfg(unix)]
#[test]
fn the_runners_own_block_counts_balance_when_the_tests_pass() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    write(dir, "t/a.test.velt", "export function test_a() {}\n");
    write(dir, "t/b.test.velt", "export function test_b() {}\n");
    let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    let o = command
        .args(["test", "--no-cache", "t"])
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_REGISTRY", dir.join("home").join("registry"))
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    let (stdout, stderr) = (
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr),
    );
    assert_eq!(o.status.code(), Some(0), "{stdout}{stderr}");
    let report = (stderr.lines().rev())
        .find(|l| l.starts_with("rc stats: retain="))
        .unwrap_or_else(|| panic!("no report of the runner's own: {stderr}"));
    let field = |name: &str| {
        (report.split_whitespace())
            .find_map(|w| w.strip_prefix(name))
            .unwrap_or_else(|| panic!("no `{name}` in {report}"))
    };
    // The string counts must be there; they balance together with the blocks
    // (`rc_stats::balance`).
    field("alloc=");
    field("free=");
    let (allocated, freed) = rc_stats::balance(report).unwrap_or_else(|| panic!("{report}"));
    assert_eq!(allocated, freed, "{report}");
}

/// Counting blocks, the runner's wait for a test file's process to end starts after its tests:
/// a file whose tests take longer than the wait passes (its process was ended mid-test, and the
/// file failed as `still running … after its tests`, when the wait counted from the start), and
/// one that leaves a timer running still fails.
#[cfg(unix)]
#[test]
fn the_wait_for_a_process_to_end_starts_after_its_tests() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    // Busy for twice the wait, then done: the process ends as soon as the tests are.
    write(
        dir,
        "t/slow.test.velt",
        "export function test_slow() {\n  const end = Date.now() + 4000;\n  \
         while (Date.now() < end) {}\n}\n\nexport function test_after() {}\n",
    );
    write(
        dir,
        "t/open.test.velt",
        "export function test_leaves_a_timer() {\n  setInterval(async () => {}, 1000);\n}\n",
    );
    let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    let o = command
        .args(["test", "--no-cache", "t"])
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_REGISTRY", dir.join("home").join("registry"))
        .env("VELT_RC_STATS", "1")
        .env("VELT_TEST_LEAK_WAIT", "2000")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        block(&stdout, "slow.test.velt")[1..],
        ["ok test_slow", "ok test_after"],
        "{stdout}"
    );
    assert_eq!(
        block(&stdout, "open.test.velt")[1..],
        [
            "ok test_leaves_a_timer",
            "FAILED t/open.test.velt (still running 2 s after its tests: a server, a connection \
             or a timer left open)",
        ],
        "{stdout}"
    );
    assert_eq!(o.status.code(), Some(1), "{stdout}");
}

/// A test that never ends fails once its process reaches the time limit (`VELT_TEST_TIMEOUT`, in
/// ms), naming the test; the tests after it run in a new process, and other files are reported.
#[test]
fn a_test_that_never_ends_times_out() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    write(
        dir,
        "t/loops.test.velt",
        "export function test_before() {}\n\nexport function test_loops() {\n  let i = 0;\n  \
         while (i >= 0) {\n    i = (i + 1) % 10;\n  }\n}\n\nexport function test_after() {}\n",
    );
    write(
        dir,
        "t/other.test.velt",
        "export function test_other() {}\n",
    );
    let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    let o = command
        .args(["test", "--no-cache", "t"])
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_REGISTRY", dir.join("home").join("registry"))
        .env("VELT_TEST_TIMEOUT", "3000")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert_eq!(
        block(&stdout, "loops.test.velt")[1..],
        [
            "ok test_before",
            "FAILED test_loops (timed out after 3 s with this test running)",
            "ok test_after",
        ],
        "{stdout}"
    );
    assert_eq!(
        block(&stdout, "other.test.velt")[1..],
        ["ok test_other"],
        "{stdout}"
    );
    assert!(stdout.contains("3 passed; 1 failed"), "{stdout}");
    assert_eq!(o.status.code(), Some(1), "{stdout}");
}

/// Failures whose messages have several lines: `toEqual` on two values too long for one line,
/// and an error whose message has a line break.
const MULTI_LINE: &str = r#"import { expect } from "velt/test";

const a = { name: "first value", items: ["one", "two", "three"], nested: { deep: true, n: 1 } };
const b = { name: "first value", items: ["one", "two", "three"], nested: { deep: true, n: 2 } };

export function test_to_equal() {
  expect(a).toEqual(b);
}

export function test_error() {
  throw new Error("first line\nsecond line");
}
"#;

/// The location of a failure follows its whole message, as Vitest prints the message and then
/// the location (#1888).
#[test]
fn the_location_follows_a_multi_line_message() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    write(dir, "t/m.test.velt", MULTI_LINE);
    let o = velt_test(dir, &["t"]);
    let stdout = String::from_utf8_lossy(&o.stdout).replace('\\', "/");
    assert_eq!(o.status.code(), Some(1), "{stdout}");
    assert_eq!(
        block(&stdout, "m.test.velt")[1..],
        [
            "FAILED test_to_equal",
            "    AssertionError: expected {",
            "      name: 'first value',",
            "      items: [ 'one', 'two', 'three' ],",
            "      nested: { deep: true, n: 1 }",
            "    } to deeply equal {",
            "      name: 'first value',",
            "      items: [ 'one', 'two', 'three' ],",
            "      nested: { deep: true, n: 2 }",
            "    } at t/m.test.velt:7:3",
            "FAILED test_error",
            "    Error: first line",
            "    second line at t/m.test.velt:11:3",
        ],
        "{stdout}"
    );
}

/// Two runs of different tests in one package build harnesses of their own (std's tests run
/// each folder of tests/std at once): a harness is named by what it is built from, not by its
/// place in the run, where both folders' shared harnesses were `harness_1` and one run linked
/// over the other's.
#[test]
fn runs_of_different_tests_build_harnesses_of_their_own() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    for folder in ["a", "b"] {
        for file in ["x", "y"] {
            let test = format!("export function test_{folder}{file}() {{}}\n");
            write(dir, &format!("t/{folder}/{file}.test.velt"), &test);
        }
    }
    for folder in ["t/a", "t/b"] {
        let o = velt_test(dir, &[folder]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
    }
    let harnesses: Vec<String> = built_files(dir)
        .into_iter()
        .filter(|n| n.starts_with("harness_"))
        .collect();
    assert_eq!(harnesses.len(), 2, "{harnesses:?}");
}

/// A harness names files from the directory `velt test` is started in, so each has its own; the
/// runner is one. Neither is linked again by a run from the other directory.
#[test]
fn runs_from_two_directories_leave_each_other_s_programs() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let manifest = "import type { Package } from \"velt/package\";\n\n\
                    export const pkg: Package = { name: \"p\", version: \"0.0.0\" };\n";
    write(dir, "package.velt", manifest);
    std::fs::create_dir_all(dir.join("t")).unwrap();
    for name in ["a", "b"] {
        let test = format!("export function test_{name}() {{}}\n");
        write(dir, &format!("t/{name}.test.velt"), &test);
    }
    // Runs from each; what is built then, with when.
    let round = || {
        for cwd in [dir.to_path_buf(), dir.join("t")] {
            let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["test", "--no-cache"])
                .arg(dir.join("t"))
                .current_dir(cwd)
                .env("VELT_HOME", dir.join("home"))
                .env("VELT_REGISTRY", dir.join("home").join("registry"))
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success(), "{stderr}");
        }
        let place = dir.join("target/velt/test");
        let time = |name: &String| {
            let program = place
                .join(name)
                .with_extension(std::env::consts::EXE_EXTENSION);
            std::fs::metadata(program).unwrap().modified().unwrap()
        };
        let files = built_files(dir).into_iter();
        files.map(|name| (time(&name), name)).collect::<Vec<_>>()
    };
    let first = round();
    assert_eq!(built(dir), ["harness", "harness", "runner"]);
    assert_eq!(round(), first);
}

/// Many runs of the same tests at once in one package (an editor and a terminal; std's tests run
/// every folder of tests/std, debug and release, each from a directory of its own), while a test
/// file changes: the runs build the runner and each harness under one name, and link it again
/// when what they build differs (the changed file; on Linux the debug info's working directory),
/// while another run starts it. None may start a file the linker is still writing: a run that
/// did failed with `cannot run ...: Permission denied` (#2026); on Windows the start failed
/// (`being used by another process`), or the link failed on the running harness and its files
/// were built alone.
#[test]
fn concurrent_runs_never_start_a_program_being_linked() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    // A package: every run builds into its `target/velt/test`, wherever it runs from.
    let manifest = "import type { Package } from \"velt/package\";\n\n\
                    export const pkg: Package = { name: \"p\", version: \"0.0.0\" };\n";
    write(dir, "package.velt", manifest);
    // Versions of `a` that compile to different code, each written whole (renamed into place).
    let write_a = |version: usize, by: usize| {
        let text = format!("export function test_a() {{\n  assertEq({version}, {version});\n}}\n");
        let part = dir.join(format!("a-{by}.part"));
        std::fs::write(&part, text).unwrap();
        std::fs::rename(&part, dir.join("t/a.test.velt")).unwrap();
    };
    std::fs::create_dir_all(dir.join("t")).unwrap();
    write_a(0, 0);
    // More files in the shared harness: each runs in a process of its own, started from it.
    for k in 0..8 {
        let test = format!("export function test_b{k}() {{}}\n");
        write(dir, &format!("t/b{k}.test.velt"), &test);
    }
    write(dir, "t/c.test.velt", C);
    let runs: usize = std::env::var("VELT_CONCURRENT_RUNS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(12);
    let tests = dir.join("t");
    let outputs: Vec<Output> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..runs)
            .map(|i| {
                let tests = &tests;
                s.spawn(move || {
                    // Some from one directory, whose harness they share, others from another.
                    let cwd = dir.join(format!("cwd-{}", i % 3));
                    std::fs::create_dir_all(&cwd).unwrap();
                    (0..4)
                        .map(|round| {
                            write_a(i * 4 + round, i);
                            crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
                                .args(["test", "--no-cache"])
                                .arg(tests)
                                .current_dir(&cwd)
                                .env("VELT_HOME", dir.join("home"))
                                .env("VELT_REGISTRY", dir.join("home").join("registry"))
                                .output()
                                .unwrap()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|t| t.join().unwrap())
            .collect()
    });
    for o in outputs {
        let stdout = String::from_utf8_lossy(&o.stdout);
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert!(
            o.status.success() && stdout.contains("10 passed; 0 failed"),
            "{}\n{stdout}{stderr}",
            o.status
        );
    }
    // No file was built alone because its shared harness failed to link.
    let mut names = built(dir);
    assert_eq!(names.iter().filter(|n| *n == "runner").count(), 1);
    names.dedup();
    assert_eq!(names, ["c_test", "harness", "runner"]);
    // Every link renamed its temporary file into place.
    let left: Vec<_> = std::fs::read_dir(dir.join("target/velt/test"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".link-") && !n.ends_with(".link-stamp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Where a link can't replace a program that runs (Windows) it moves it aside, and for a moment there is none of
/// that name (`link.rs`): a run that starts it then looks again. Here the program does that to itself, and ends:
/// the rest of its tests needs another start.
#[test]
fn a_program_that_is_being_replaced_is_started_when_it_is_there_again() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let text = "import { renameSync } from \"velt/fs\";\n\n\
                export function test_a() {\n  \
                renameSync(process.argv[0], `${process.argv[0]}.old-1-0`);\n  process.exit(3);\n}\n\n\
                export function test_b() {}\n";
    write(dir, "t/a.test.velt", text);
    let ended = std::sync::atomic::AtomicBool::new(false);
    let out = std::thread::scope(|s| {
        s.spawn(|| {
            while !ended.load(std::sync::atomic::Ordering::Relaxed) {
                if let Some(aside) = moved_aside(dir) {
                    // So long the runner finds none.
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    std::fs::rename(&aside, aside.with_extension("")).unwrap();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["test", "--no-cache", "t"])
            .current_dir(dir)
            .env("VELT_HOME", dir.join("home"))
            .output()
            .unwrap();
        ended.store(true, std::sync::atomic::Ordering::Relaxed);
        out
    });
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("ok test_b"), "{said}");
    assert!(said.contains("1 passed; 1 failed"), "{said}");
}

/// The program below `dir` that a test moved aside.
fn moved_aside(dir: &Path) -> Option<std::path::PathBuf> {
    let paths = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
    paths.into_iter().find_map(|path| match path.is_dir() {
        true => moved_aside(&path),
        false => Some(path).filter(|p| p.to_string_lossy().ends_with(".old-1-0")),
    })
}
