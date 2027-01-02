//! The standard library's tests: its black-box behaviour tests, the test files of each
//! `tests/std/<module>/`, and its white-box tests next to the code, the
//! `std/<module>/<name>.test.velt` files (docs/internals/design/std-layout.md §9). They run by
//! directory ([`Unit`]), with `velt test <dir>`, in a debug build that also checks that each test
//! file's process frees every block it allocates (`VELT_RC_STATS=1`, as the goldens' `// check: no leaks`) and uses the checking
//! allocator (`VELT_DEBUG_ALLOC=1`, as the goldens' debug runs), and in a release build, with
//! `--no-cache` (every test runs). The runs of one shard in one mode share a temporary directory
//! for their build output (see [`Work`]). A file where no test ran fails too. The directories are
//! split into [`SHARDS`] tests (`std_modules_pass_their_tests_shard_<k>`).
//! CONTRIBUTING.md "Golden or `velt test`?" says which tests go here.
//!
//! Filter with `VELT_STD_TESTS=<module>` (several separated by `,`; `std` names the white-box
//! tests). A shard's runs are killed 18 minutes after it starts (`VELT_STD_TESTS_TIMEOUT`, in
//! seconds), and a killed run's report names the files it had not reported yet ([`shard_limit`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod no_window;
mod process_tree;
mod test_dir;
mod test_jobs;
mod timed_output;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// The directories to run `velt test` in, after the `VELT_STD_TESTS` filter: the modules with
/// tests (`tests/std/<module>/`), sorted, then `std/` itself (its white-box tests).
fn modules(root: &Path) -> Vec<PathBuf> {
    let filter = std::env::var("VELT_STD_TESTS").unwrap_or_default();
    let wanted = |name: &str| filter.is_empty() || filter.split(',').any(|f| f.trim() == name);
    let mut modules: Vec<PathBuf> = std::fs::read_dir(root.join("tests/std"))
        .expect("tests/std")
        .flatten()
        .map(|e| e.path())
        // `target/`: the build output of `velt test` in the package tests/std is (its
        // `package.velt` depends on the HTTP server for the clients' tests).
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "target"))
        .filter(|p| wanted(&p.file_name().unwrap().to_string_lossy()))
        .collect();
    modules.sort();
    if wanted("std") {
        modules.push(root.join("std"));
    }
    modules
}

/// Does test file `file` declare a test: a `describe(` or `it(` block, or an exported `test_*`
/// function? A few files only hold what others import (std/net/tls/x509/parts.test.velt's
/// certificates), so they run none.
fn declares_tests(file: &Path) -> bool {
    let src = std::fs::read_to_string(file).unwrap_or_default();
    src.lines().map(str::trim_start).any(|l| {
        l.starts_with("describe(")
            || l.starts_with("it(")
            || l.starts_with("export function test_")
            || l.starts_with("export async function test_")
    })
}

/// Where the `velt test` runs of one shard work. A run puts its runner (the program that starts
/// each test file's process, the same for every file) and its harnesses in the `target/` of the
/// package of the file, or else of its working directory, and builds nothing again that its
/// build stamp says is unchanged. So the runs of a shard share a working directory per mode: the
/// white-box tests build the runner once per shard and mode instead of once per run. The modes
/// don't share one, so a file's debug and release runs, which may run at once, never share a
/// working directory.
///
/// `VELT_HOME` is part of what the build stamp compares, so every run uses the same one: the
/// runner of `tests/std`'s package, which goes in `tests/std/target/`, is then built once for all
/// shards instead of once per run (with `--no-cache`, a run still runs every test).
struct Work {
    dir: test_dir::TestDir,
    home: PathBuf,
}

impl Work {
    fn new() -> Work {
        let dir = test_dir::TestDir::new();
        for mode in ["debug", "release"] {
            std::fs::create_dir(dir.path().join(mode)).expect("work dir");
        }
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("std_tests_home");
        std::fs::create_dir_all(&home).expect("VELT_HOME");
        Work { dir, home }
    }

    /// The working directory of the runs in debug or `release`.
    fn dir(&self, release: bool) -> PathBuf {
        let mode = if release { "release" } else { "debug" };
        self.dir.path().join(mode)
    }

    fn home(&self) -> &Path {
        &self.home
    }
}

/// How long a shard's runs may take in all (`VELT_STD_TESTS_TIMEOUT`, seconds; 18 minutes): a run
/// still going then is killed, and reported with what it printed so far and the files it had not
/// reported yet, one of which hangs. Just under CI's limit on a test (20 minutes,
/// `.config/nextest.toml`), which kills the whole shard and says nothing about which of its files
/// hung, and must stay under it; well above a healthy shard's time (std/net's took up to 14
/// minutes on the Windows runner), which it must not cut short.
fn shard_limit() -> Duration {
    let secs = std::env::var("VELT_STD_TESTS_TIMEOUT").ok();
    Duration::from_secs(secs.and_then(|s| s.parse().ok()).unwrap_or(1080))
}

/// `velt test` of `dir`, a directory of test files ([`Unit`]; `--release`, or a debug build
/// counting blocks), killed at `deadline`: `None` if all its tests passed and each of `files` ran
/// at least one (or none, for a test file that declares none, [`declares_tests`]), else the report.
fn run_tests(
    dir: &Path,
    files: &[PathBuf],
    release: bool,
    work: &Work,
    deadline: Instant,
) -> Option<String> {
    let mode = if release { "release" } else { "debug" };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Some(format!(
            "{} ({mode}): not run: the shard's {} s ran out first",
            dir.display(),
            shard_limit().as_secs()
        ));
    }
    let mut command = no_window::command(env!("CARGO_BIN_EXE_velt"));
    command.arg("test").arg(dir).arg("--no-cache");
    test_jobs::cap(&mut command);
    if release {
        // No block counters there: an exported `VELT_RC_STATS=1` would fail every file.
        command.arg("--release").env_remove("VELT_RC_STATS");
    } else {
        command.env("VELT_RC_STATS", "1");
        // As the goldens' debug runs: the checking allocator (a use after free aborts), unless
        // the caller chose otherwise (`VELT_DEBUG_ALLOC=0`).
        if std::env::var_os("VELT_DEBUG_ALLOC").is_none() {
            command.env("VELT_DEBUG_ALLOC", "1");
        }
    }
    command
        .current_dir(work.dir(release))
        .env("VELT_HOME", work.home())
        .env("VELT_REGISTRY", work.home().join("registry"))
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1");
    let (out, killed) = timed_output::output_within(&mut command, left);
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !killed && !out.status.success() && only_known_leaks(&stdout) {
        return None;
    }
    let why = if killed {
        unfinished(&stdout, files)
    } else if !out.status.success() {
        format!("`velt test` failed ({})", out.status)
    } else {
        ran_too_few(&stdout, files)?
    };
    Some(format!(
        "{} ({mode}): {why}\n{stdout}{}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    ))
}

/// Why a run of test files `files` that exited successfully, printing `stdout`, still failed: no
/// summary line, or a file that declares tests ran none. None passed in all is right only for a
/// run of files that declare none: a file run on its own ([`units`]) that only holds what others
/// import.
fn ran_too_few(stdout: &str, files: &[PathBuf]) -> Option<String> {
    let idle: Vec<String> = (files.iter())
        .filter(|f| passed_in(stdout, f) == 0 && declares_tests(f))
        .map(|f| f.display().to_string())
        .collect();
    match passed_tests(stdout) {
        None => Some("`velt test` ran no tests".into()),
        Some(0) if !idle.is_empty() => Some("`velt test` ran no tests".into()),
        _ if !idle.is_empty() => Some(format!("`velt test` ran no tests of {}", idle.join(", "))),
        _ => None,
    }
}

/// Why a run killed at the shard's limit failed, from what it printed (`stdout`) of its test
/// files `files`: the files it had not reported yet (a file is reported once its process ended),
/// among them the one that hangs.
fn unfinished(stdout: &str, files: &[PathBuf]) -> String {
    let open: Vec<String> = (files.iter())
        .filter(|f| !reported(stdout, f))
        .map(|f| f.display().to_string())
        .collect();
    format!(
        "`velt test` was still running at the shard's limit of {} s, killed; {} of its {} files \
         reported, not yet: {}",
        shard_limit().as_secs(),
        files.len() - open.len(),
        files.len(),
        open.join(", ")
    )
}

/// Test files known to leave blocks unfreed, with the issue that tracks it or why: their leak is
/// reported, but doesn't fail the run. Most since the executor in Velt (#2649's switch); the
/// symbol records' test keeps its symbols' heap descriptions, which a record holds for the
/// process (std/lang/symbol/record.velt), counted since the leak check adds the heap strings.
const KNOWN_LEAKS: &[(&str, &str)] = &[
    (
        "std/lang/symbol/record.test.velt",
        "kept: a symbol's record keeps its description",
    ),
    ("tests/std/fetch/h2.test.velt", "#2842"),
    ("tests/std/fetch/wire.test.velt", "#2842"),
    ("tests/std/websocket/client.test.velt", "#2842"),
    ("std/net/tls/rfc8448.test.velt", "#2924"),
    ("std/net/tls/tls_engine.test.velt", "#2924"),
    ("std/sync/hand_off.test.velt", "#2924"),
];

/// Did the run of `velt test` printing `stdout` fail only by known leaks ([`KNOWN_LEAKS`])? Every
/// `FAILED` line is then a leak line of a listed file; each is reported.
fn only_known_leaks(stdout: &str) -> bool {
    let failed: Vec<&str> = (stdout.lines().map(str::trim))
        .filter(|l| l.starts_with("FAILED "))
        .collect();
    let known = |line: &str| {
        let path = line.trim_start_matches("FAILED ").replace('\\', "/");
        line.ends_with(" blocks not freed)")
            && KNOWN_LEAKS
                .iter()
                .find(|(f, _)| path.contains(f))
                .inspect(|(f, issue)| {
                    println!("std tests: {f} leaks, known ({issue})");
                })
                .is_some()
    };
    !failed.is_empty() && failed.iter().all(|l| known(l))
}

/// How many tests of test file `file` passed in the run of `velt test` printing `stdout`: the
/// `ok <test>` lines after its `running <file>` line, up to the next file's.
fn passed_in(stdout: &str, file: &Path) -> usize {
    let mut lines = stdout.lines().map(str::trim);
    if !lines.any(|l| runs(l, file)) {
        return 0;
    }
    lines
        .take_while(|l| !l.starts_with("running "))
        .filter(|l| l.starts_with("ok "))
        .count()
}

/// Did the run of `velt test` printing `stdout` report test file `file` (its `running` line)?
fn reported(stdout: &str, file: &Path) -> bool {
    stdout.lines().any(|l| runs(l.trim(), file))
}

/// Is `line` the `running <file>` line of test file `file`, whatever the note after its path and
/// the slashes the path is printed with?
fn runs(line: &str, file: &Path) -> bool {
    let slashes = |s: &str| s.replace('\\', "/");
    let header = format!("running {}", slashes(&file.display().to_string()));
    let line = slashes(line);
    line == header || line.starts_with(&format!("{header} ("))
}

/// N from the summary line `test result: ok. N passed; 0 failed`, if it is there.
fn passed_tests(stdout: &str) -> Option<usize> {
    stdout.lines().find_map(|line| {
        line.trim()
            .strip_prefix("test result: ok. ")?
            .strip_suffix(" passed; 0 failed")?
            .parse()
            .ok()
    })
}

/// The shards the test files are split into (#3481): one test each, which nextest runs in
/// parallel, so none of them nears the slow-test limit (all of them in one test took 19 minutes on
/// the Windows runner), and a failure names a smaller set of files.
const SHARDS: usize = 8;

/// The `velt test` runs a shard keeps going at once.
const RUNS_AT_ONCE: usize = 2;

/// Is `p` a test file (`*.test.velt`, `.test.ts`, `.test.tsx`)?
fn is_test_file(p: &Path) -> bool {
    let name = p.file_name().unwrap_or_default().to_string_lossy();
    [".test.velt", ".test.ts", ".test.tsx"]
        .iter()
        .any(|s| name.ends_with(s))
}

/// The test files under `dir`, outside build output (`target/`), appended to `out`.
fn test_files_in(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for p in entries.flatten().map(|e| e.path()) {
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target") {
                test_files_in(&p, out);
            }
        } else if is_test_file(&p) {
            out.push(p);
        }
    }
}

/// Every test file of the modules [`modules`] gives, sorted.
fn test_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for m in modules(root) {
        test_files_in(&m, &mut files);
    }
    files.sort();
    files
}

/// A directory that one `velt test` run tests, and its test files (every test file under it); or
/// a test file run on its own (see [`units`]), and that file.
///
/// `velt test <dir>` builds one harness for all of its files that only declare (and one of its
/// own for each file whose top level runs code), and the runner once; each file still runs in a
/// process of its own. A run per file built both for every file: 172 files took about seven
/// times the CPU of the same files run by directory (#3635).
#[derive(Debug, PartialEq)]
struct Unit {
    dir: PathBuf,
    files: Vec<PathBuf>,
}

/// The directories the test files `files` (sorted) are run by: the shallowest directory above
/// each file, below `tests/std/` or `std/`, that holds a test file itself. Its subdirectories'
/// test files are its own, so no two units share a file.
///
/// Except where a few files of a directory would pull in a larger tree: a unit with more files
/// than a shard's share (`files` over [`SHARDS`]) whose own files (those directly in its
/// directory) are fewer than its subdirectories' doesn't take them. Its own files then run one by
/// one (their unit is the file) and its subdirectories are units of their own, by the same rule.
/// A unit is one run of one shard, so its time is the least that shard takes: `std/net/tls/`
/// alone took 878 s of the shard's 1080 s limit on the Linux runner, and one test file in
/// `std/net/` made it all of `std/net/**`, past the limit. A unit whose own files are most of it
/// stays one run: run one by one, each file builds its own harness, and splitting `std/net/tls`
/// that way cost the shards a quarter more time in all without making the slowest one faster.
fn units(root: &Path, files: &[PathBuf]) -> Vec<Unit> {
    let share = files.len().div_ceil(SHARDS);
    let mut units = vec![];
    let mut todo = group(&[root.join("tests/std"), root.join("std")], files);
    while let Some(unit) = todo.pop() {
        let own = (unit.files.iter())
            .filter(|f| f.parent() == Some(unit.dir.as_path()))
            .count();
        if unit.files.len() <= share || own * 2 >= unit.files.len() {
            units.push(unit);
            continue;
        }
        let (own, under): (Vec<PathBuf>, Vec<PathBuf>) =
            (unit.files.into_iter()).partition(|f| f.parent() == Some(unit.dir.as_path()));
        units.extend(own.into_iter().map(|f| Unit {
            dir: f.clone(),
            files: vec![f],
        }));
        todo.extend(group(&[unit.dir], &under));
    }
    units.sort_by(|a, b| a.dir.cmp(&b.dir));
    units
}

/// The test files `files` (sorted) grouped by the shallowest directory above each, below the one
/// of `tops` it is under, that holds one of `files` itself.
fn group(tops: &[PathBuf], files: &[PathBuf]) -> Vec<Unit> {
    let holds: std::collections::HashSet<&Path> = files.iter().filter_map(|f| f.parent()).collect();
    let mut units: std::collections::BTreeMap<PathBuf, Vec<PathBuf>> = Default::default();
    for f in files {
        let top = tops.iter().find(|t| f.starts_with(t));
        let dir = (f.ancestors().skip(1))
            .take_while(|d| top.is_some_and(|t| *d != t.as_path()))
            .filter(|d| holds.contains(d))
            .last()
            .unwrap_or_else(|| f.parent().expect("ICE: a test file without a directory"));
        units.entry(dir.to_path_buf()).or_default().push(f.clone());
    }
    (units.into_iter())
        .map(|(dir, files)| Unit { dir, files })
        .collect()
}

/// The units of shard `shard`. The units are dealt out largest first (by their number of test
/// files) to the shard with the fewest files so far, so the shards' times stay close.
fn shard_of(units: &[Unit], shard: usize) -> Vec<&Unit> {
    let mut order: Vec<&Unit> = units.iter().collect();
    order.sort_by(|a, b| b.files.len().cmp(&a.files.len()).then(a.dir.cmp(&b.dir)));
    let mut load = [0usize; SHARDS];
    let mut mine = vec![];
    for unit in order {
        let k = (0..SHARDS).min_by_key(|&k| (load[k], k)).unwrap();
        load[k] += unit.files.len();
        if k == shard {
            mine.push(unit);
        }
    }
    mine
}

/// Runs the test directories of shard `shard`, each in a debug and a release build, all of them
/// within [`shard_limit`] of the start (the runtime's build counts, as for CI's limit).
fn std_shard(shard: usize) {
    let deadline = Instant::now() + shard_limit();
    let root = root();
    let files = test_files(&root);
    assert!(
        !files.is_empty(),
        "no test files under tests/std or std (VELT_STD_TESTS={:?})",
        std::env::var("VELT_STD_TESTS").unwrap_or_default()
    );
    let units = units(&root, &files);
    let runs: Vec<(&Unit, bool)> = shard_of(&units, shard)
        .into_iter()
        .flat_map(|u| [false, true].map(|release| (u, release)))
        .collect();
    let work = Work::new();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..RUNS_AT_ONCE {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((unit, release)) = runs.get(i) else {
                    break;
                };
                if let Some(report) = run_tests(&unit.dir, &unit.files, *release, &work, deadline) {
                    failures.lock().unwrap().push(report);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "std tests, shard {shard} of {SHARDS}: {} failures\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

macro_rules! std_shards {
    ($($name:ident = $shard:literal),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                std_shard($shard);
            }
        )*
        /// Every shard has a test function.
        const SHARD_TESTS: &[usize] = &[$($shard),*];
    };
}

std_shards! {
    std_modules_pass_their_tests_shard_0 = 0,
    std_modules_pass_their_tests_shard_1 = 1,
    std_modules_pass_their_tests_shard_2 = 2,
    std_modules_pass_their_tests_shard_3 = 3,
    std_modules_pass_their_tests_shard_4 = 4,
    std_modules_pass_their_tests_shard_5 = 5,
    std_modules_pass_their_tests_shard_6 = 6,
    std_modules_pass_their_tests_shard_7 = 7,
}

/// The shards together run every test file under tests/std and std exactly once: the list they
/// split is every test file found by a walk of its own (without the `VELT_STD_TESTS` filter), each
/// file is in one unit of one shard, and a unit's files are exactly the test files under its
/// directory, which `velt test <dir>` runs (or its one file, for a file run on its own).
#[test]
fn every_std_test_file_is_in_one_shard() {
    let root = root();
    assert_eq!(SHARD_TESTS, (0..SHARDS).collect::<Vec<_>>().as_slice());
    let mut all = Vec::new();
    test_files_in(&root.join("tests/std"), &mut all);
    test_files_in(&root.join("std"), &mut all);
    all.sort();
    if std::env::var_os("VELT_STD_TESTS").is_none() {
        assert_eq!(
            test_files(&root),
            all,
            "the shards' list misses or adds test files"
        );
    }
    let units = units(&root, &all);
    for unit in &units {
        let mut under = Vec::new();
        if unit.dir.is_file() {
            under.push(unit.dir.clone());
        } else {
            test_files_in(&unit.dir, &mut under);
        }
        under.sort();
        assert_eq!(under, unit.files, "{}: not its files", unit.dir.display());
    }
    let mut seen: Vec<PathBuf> = (0..SHARDS)
        .flat_map(|k| shard_of(&units, k))
        .flat_map(|u| u.files.clone())
        .collect();
    seen.sort();
    assert_eq!(seen, all, "a test file is in no shard, or in two");
    assert!(all.len() > 100, "only {} std test files found", all.len());
    assert!(
        (0..SHARDS).all(|k| !shard_of(&units, k).is_empty()),
        "a shard has no tests"
    );
}

/// A run that passed none fails unless none of its files declares a test: a file of certificates
/// the others import (std/net/tls/verifier_vectors.test.velt), run on its own, passes.
#[test]
fn a_run_of_files_declaring_no_tests_passes_none() {
    let dir = test_dir::TestDir::new();
    let data = dir.path().join("data.test.velt");
    let tests = dir.path().join("t.test.velt");
    std::fs::write(&data, "export const CERT: string = \"x\";\n").unwrap();
    std::fs::write(&tests, "it(\"one\", () => {});\n").unwrap();
    let none = |files: &[&PathBuf]| {
        let mut out = String::new();
        for f in files {
            out.push_str(&format!("running {}\n", f.display()));
        }
        out.push_str("test result: ok. 0 passed; 0 failed\n");
        out
    };
    assert_eq!(
        ran_too_few(&none(&[&data]), std::slice::from_ref(&data)),
        None
    );
    assert!(ran_too_few(&none(&[&data, &tests]), &[data.clone(), tests.clone()]).is_some());
    assert!(
        ran_too_few("", std::slice::from_ref(&data)).is_some(),
        "no summary line"
    );
}

/// A file's passing tests are counted from its `running` line to the next file's, whatever the
/// note after its path and the slashes the path is printed with.
#[test]
fn passing_tests_are_counted_per_file() {
    let out = "running /r/a.test.velt\nok one\nok two\nrunning C:\\r\\b.test.velt (ran: not \
               cacheable, it uses the network)\nFAILED three\nrunning /r/c.test.velt\nok four\n\n\
               test result: FAILED. 3 passed; 1 failed\n";
    assert_eq!(passed_in(out, Path::new("/r/a.test.velt")), 2);
    assert_eq!(passed_in(out, Path::new("C:/r/b.test.velt")), 0);
    assert_eq!(passed_in(out, Path::new("/r/c.test.velt")), 1);
    assert_eq!(passed_in(out, Path::new("/r/d.test.velt")), 0);
}

/// A run killed at the shard's limit is reported with the files it had not reported yet: those
/// without their `running` line, whatever the note after a reported one's path.
#[test]
fn a_killed_run_names_the_files_it_had_not_reported() {
    let out = "running /r/a.test.velt\nok one\nrunning /r/c.test.velt (ran: not cacheable, it \
               uses the network)\nok two\n";
    let files: Vec<PathBuf> = ["a", "b", "c", "d"]
        .map(|f| PathBuf::from(format!("/r/{f}.test.velt")))
        .into();
    let why = unfinished(out, &files);
    assert!(
        why.ends_with("2 of its 4 files reported, not yet: /r/b.test.velt, /r/d.test.velt"),
        "{why}"
    );
}

/// A test file whose test waits an hour once the file `marker` exists.
fn waits_once_marked(marker: &Path) -> String {
    let marker = marker.display().to_string().replace('\\', "/");
    format!(
        "import {{ existsSync }} from \"velt/fs\";\nimport {{ describe, expect, it }} from \
         \"velt/test\";\n\ndescribe(\"marked\", () => {{\n  it(\"waits an hour once marked\", \
         async () => {{\n    if (existsSync(\"{marker}\")) {{\n      await new Promise<void>(\
         (resolve) => {{\n        setTimeout(() => resolve(), 3600000);\n      }});\n    }}\n    \
         expect(true).toBe(true);\n  }});\n}});\n"
    )
}

/// A run still going at the shard's deadline is killed with every process it started (the test
/// file's process holds the output pipes too: reading them would wait for it), and the report
/// names the file that hangs, not yet reported, and not the one that passed. The first run, the
/// marker not there yet, builds both files and passes, so the second starts at once. The marker is
/// in a directory of its own: a new file beside the tests has the second run check and build them
/// again, half a second's work on an idle machine and many times that on a busy one (#8456).
#[test]
fn a_run_past_the_deadline_is_killed_and_names_the_file_that_hangs() {
    let src = test_dir::TestDir::new();
    let quick = src.path().join("a_quick.test.velt");
    let hangs = src.path().join("b_hangs.test.velt");
    let marked = test_dir::TestDir::new();
    let marker = marked.path().join("hang");
    std::fs::write(
        &quick,
        "import { describe, expect, it } from \"velt/test\";\n\ndescribe(\"quick\", () => {\n  \
         it(\"passes\", () => {\n    expect(1).toBe(1);\n  });\n});\n",
    )
    .unwrap();
    std::fs::write(&hangs, waits_once_marked(&marker)).unwrap();
    let files = vec![quick.clone(), hangs.clone()];
    let work = Work::new();
    let far = Instant::now() + Duration::from_secs(600);
    assert_eq!(run_tests(src.path(), &files, false, &work, far), None);
    std::fs::write(&marker, "").unwrap();
    let start = Instant::now();
    let limit = Duration::from_secs(20);
    let report = run_tests(src.path(), &files, false, &work, start + limit)
        .expect("a run past its deadline fails");
    // timing: the run is killed at its deadline, 20 s, instead of the test's hour.
    assert!(start.elapsed() < limit * 3, "{report}");
    assert!(
        report.contains("still running at the shard's limit"),
        "{report}"
    );
    assert!(
        report.contains(&format!(
            "1 of its 2 files reported, not yet: {}",
            hangs.display()
        )),
        "{report}"
    );
    assert!(!report.contains("still open"), "{report}");
}

/// A file's unit is the shallowest directory above it that holds a test file, so a directory's
/// subdirectories go with it, and two sibling directories are units of their own.
#[test]
fn test_files_run_by_the_shallowest_directory_holding_one() {
    let root = Path::new("/r");
    let files: Vec<PathBuf> = [
        "std/a/b/x.test.velt",
        "std/a/y.test.velt",
        "std/c/d/z.test.velt",
        "std/c/e/w.test.velt",
        // A flat module, so that a shard's share is 2 files and `std/a` is within it.
        "std/f/q0.test.velt",
        "std/f/q1.test.velt",
        "std/f/q2.test.velt",
        "std/f/q3.test.velt",
        "tests/std/m/v.test.velt",
    ]
    .iter()
    .map(|f| root.join(f))
    .collect();
    let dirs: Vec<(PathBuf, usize)> = (units(root, &files).into_iter())
        .map(|u| (u.dir, u.files.len()))
        .collect();
    let want: Vec<(PathBuf, usize)> = [
        ("std/a", 2),
        ("std/c/d", 1),
        ("std/c/e", 1),
        ("std/f", 4),
        ("tests/std/m", 1),
    ]
    .iter()
    .map(|(d, n)| (root.join(d), *n))
    .collect();
    assert_eq!(dirs, want);
}

/// A directory whose few own test files would pull in a larger tree, past a shard's share,
/// doesn't take it: its own files run one by one, its subdirectories by the same rule. A
/// directory whose own files are most of its unit, or a unit within the share, keeps its
/// subdirectories.
#[test]
fn a_few_files_dont_pull_a_large_tree_into_one_run() {
    let root = Path::new("/r");
    let mut names = vec!["std/n/top.test.velt".to_string()];
    names.extend((0..6).map(|i| format!("std/n/t/a{i}.test.velt")));
    names.extend((0..3).map(|i| format!("std/n/t/x/b{i}.test.velt")));
    names.extend((0..2).map(|i| format!("std/n/w/c{i}.test.velt")));
    names.extend((0..8).map(|i| format!("std/k/d{i}.test.velt")));
    names.extend((0..3).map(|i| format!("std/k/s/e{i}.test.velt")));
    names.extend(
        [
            "std/e/f.test.velt",
            "std/e/g/h.test.velt",
            "std/e/g/i.test.velt",
        ]
        .map(String::from),
    );
    names.sort();
    let files: Vec<PathBuf> = names.iter().map(|f| root.join(f)).collect();
    assert_eq!(files.len().div_ceil(SHARDS), 4, "the share");
    let dirs: Vec<(PathBuf, usize)> = (units(root, &files).into_iter())
        .map(|u| (u.dir, u.files.len()))
        .collect();
    let want: Vec<(PathBuf, usize)> = [
        ("std/e", 3),
        ("std/k", 11),
        ("std/n/t", 9),
        ("std/n/top.test.velt", 1),
        ("std/n/w", 2),
    ]
    .iter()
    .map(|(d, n)| (root.join(d), *n))
    .collect();
    assert_eq!(dirs, want);
}

#[test]
fn navigator_names_this_toolchain_version() {
    // `navigator.userAgent` is `"Velt/<version>"`, written in std (it has no other source of the
    // version): a release that bumps the version updates it here.
    let src = std::fs::read_to_string(root().join("std/lang/navigator/navigator.velt"))
        .expect("navigator.velt");
    let ua = format!("return \"Velt/{}\";", env!("CARGO_PKG_VERSION"));
    assert!(
        src.contains(&ua),
        "std/lang/navigator/navigator.velt: expected `{ua}`"
    );
}
