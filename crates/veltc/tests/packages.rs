//! The repository's packages (`packages/<name>/`, libraries that leave std and later move to
//! repositories of their own, docs/internals/design/std-layout.md §3): `velt test` in each, as
//! their users run it, one test per package ([`package_tests`]; packages/sqlite's files are split
//! over eight, each running `velt test <file>` for its share in turn) in a debug build with the checking
//! allocator (`VELT_DEBUG_ALLOC=1`: a use after free or a double free aborts, and the block
//! counters on: `VELT_RC_STATS=1`, so a test file that leaves a block unfreed fails). The release
//! builds, most of the time, are ignored tests (`-- --ignored`), which the nightly run has, as is
//! the debug build of packages/sqlite outside Linux (its flake run on Windows and macOS). A run
//! (or shard) is killed after 10 minutes, 15 in release (`VELT_PACKAGES_TIMEOUT`, in seconds), and its
//! report names the test files it had not reported yet. A package with C
//! `sources` builds them with zig first (into `packages/<name>/target/velt-native/`, kept between
//! runs, as `velt` does for any package that it builds locally). A package where no test ran fails
//! too.
//!
//! Programs that must not compile are `tests/errors/<name>.velt` with a `<name>.err` beside them,
//! as in the goldens: `velt check` of the program, in the package, must fail, and its output must
//! contain every non-empty line of the `.err` (`velt test` runs only `*.test.velt` files).
//!
//! Tests that need a database server read its URL from the environment and do nothing without it:
//! `VELT_TEST_PG_URL` (packages/postgres), `VELT_TEST_REDIS_URL`, `VELT_TEST_REDISS_URL` and
//! `VELT_TEST_REDISS_CA` (packages/redis). `scripts/linux-check.sh --services` starts the servers
//! and sets them, as CI does; without them this test says which were not set.
//!
//! packages/gui opens windows: its tests run on Linux only, against an X server of their own
//! (`Xvfb`: GitHub's Ubuntu runners have it; without it they are skipped, except in CI), started
//! per run and named to the tests by `DISPLAY`.
//!
//! Filter with `VELT_PACKAGES=<name>` (several separated by `,`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod no_window;
mod process_tree;
mod test_dir;
mod test_jobs;
mod timed_output;
mod xvfb;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// The packages (`packages/<name>/package.velt`), sorted, after the `VELT_PACKAGES` filter.
fn packages(root: &Path) -> Vec<PathBuf> {
    let filter = std::env::var("VELT_PACKAGES").unwrap_or_default();
    let wanted = |name: &str| filter.is_empty() || filter.split(',').any(|f| f.trim() == name);
    let mut packages: Vec<PathBuf> = std::fs::read_dir(root.join("packages"))
        .expect("packages")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("package.velt").is_file())
        .filter(|p| wanted(&p.file_name().unwrap().to_string_lossy()))
        .collect();
    packages.sort();
    packages
}

/// How long one package's `velt test`, or one shard's runs, may take (`VELT_PACKAGES_TIMEOUT`,
/// seconds): under CI's limit on a test (20 minutes, `.config/nextest.toml`), which doesn't say
/// what hung, and several times what the slowest takes (a shard of packages/sqlite: 1.5 minutes
/// in debug on 4 Linux cores).
fn limit(release: bool) -> Duration {
    let secs = std::env::var("VELT_PACKAGES_TIMEOUT").ok();
    let default = if release { 900 } else { 600 };
    Duration::from_secs(secs.and_then(|s| s.parse().ok()).unwrap_or(default))
}

/// The test files (`*.test.velt`) under `dir`, outside `target/`, appended to `out`.
fn test_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read a package").flatten() {
        let p = e.path();
        if p.is_dir() {
            if e.file_name() != "target" && e.file_name() != "node_modules" {
                test_files(&p, out);
            }
        } else if e.file_name().to_string_lossy().ends_with(".test.velt") {
            out.push(p);
        }
    }
}

/// The test files `files` (paths in the package, with `/`) that the killed run of `velt test`
/// printing `stdout` had not reported (`running <path>`, printed once the file's process ended):
/// the one that hangs is among them.
fn unreported<'a>(stdout: &str, files: &'a [String]) -> Vec<&'a str> {
    let stdout = stdout.replace('\\', "/");
    // The longest file name a reported path ends with: `tests/a.test.velt` is not the report of
    // a root `a.test.velt` too.
    let ran: Vec<&str> = (stdout.lines())
        .filter_map(|l| l.trim().strip_prefix("running "))
        .map(|l| l.split(" (").next().unwrap_or(l))
        .filter_map(|path| {
            (files.iter().map(String::as_str))
                .filter(|f| path == *f || path.ends_with(&format!("/{f}")))
                .max_by_key(|f| f.len())
        })
        .collect();
    (files.iter().map(String::as_str))
        .filter(|f| !ran.contains(f))
        .collect()
}

/// The test files of `package`: paths in it with `/`, sorted.
fn package_files(package: &Path) -> Vec<String> {
    let mut files = vec![];
    test_files(package, &mut files);
    let mut files: Vec<String> = (files.iter().filter_map(|f| f.strip_prefix(package).ok()))
        .map(|f| f.to_string_lossy().replace('\\', "/"))
        .collect();
    files.sort();
    files
}

/// Shard `k` of `n` (from 1) of the sorted `files`: every `n`th, from the `k`th. A new file
/// lands in a shard by itself, and the slow ones, spread through the sorted names, spread over
/// the shards.
fn shard_of(files: &[String], (k, n): (usize, usize)) -> Vec<String> {
    (files.iter().skip(k - 1).step_by(n)).cloned().collect()
}

/// `velt test` in `package` (`--release`, or a debug build with the checking allocator), or with
/// a `shard`, `velt test <file>` for each of its files in turn: `None` if they ran at least one
/// test and all passed within the [`limit`], else the report. `lock` is dropped once the first
/// run ended: it built the package's C libraries, which the other shards' runs then find.
fn run_tests(
    package: &Path,
    release: bool,
    shard: Option<(usize, usize)>,
    lock: std::fs::File,
    display: Option<&str>,
) -> Option<String> {
    let all = package_files(package);
    let files = shard.map_or_else(|| all.clone(), |s| shard_of(&all, s));
    let runs: Vec<Option<&str>> = match shard {
        Some(_) => files.iter().map(|f| Some(f.as_str())).collect(),
        None => vec![None],
    };
    let registry = test_dir::TestDir::new();
    let limit = limit(release);
    let start = Instant::now();
    let mut lock = Some(lock);
    let (mut stdout, mut stderr) = (String::new(), String::new());
    let mut passed = 0;
    let mut why = None;
    for file in runs {
        let mut command = no_window::command(env!("CARGO_BIN_EXE_velt"));
        command.arg("test");
        command.args(file);
        test_jobs::cap(&mut command);
        if release {
            // No block counters in a release runtime: an exported `VELT_RC_STATS=1` would fail
            // every file.
            command.arg("--release").env_remove("VELT_RC_STATS");
        } else {
            command.env("VELT_RC_STATS", "1");
            if std::env::var_os("VELT_DEBUG_ALLOC").is_none() {
                command.env("VELT_DEBUG_ALLOC", "1");
            }
        }
        if let Some(display) = display {
            command.env("DISPLAY", display);
        }
        command
            .current_dir(package)
            // A registry of their own: never the public one (they have only path dependencies).
            .env("VELT_REGISTRY", registry.path())
            // What the tests of velt-cli and velt-launcher build the programs they start with.
            .env("VELT_TEST_COMPILER", env!("CARGO_BIN_EXE_velt"))
            .env_remove("VELT_CLI")
            .env_remove("CLICOLOR_FORCE")
            .env("NO_COLOR", "1");
        let left = limit.saturating_sub(start.elapsed());
        let (out, killed) = timed_output::output_within(&mut command, left);
        lock = None;
        let out_text = String::from_utf8_lossy(&out.stdout);
        stdout.push_str(&out_text);
        stderr.push_str(&String::from_utf8_lossy(&out.stderr));
        let what = file.map_or_else(|| "`velt test`".into(), |f| format!("`velt test {f}`"));
        if killed || left.is_zero() {
            let left = unreported(&stdout, &files);
            why = Some(format!(
                "{what} was still running after {} s, killed; {} of its {} test files reported, \
                 not yet: {}",
                limit.as_secs(),
                files.len() - left.len(),
                files.len(),
                left.join(", ")
            ));
        } else if !out.status.success() {
            why = Some(format!("{what} failed ({})", out.status));
        } else {
            passed += passed_tests(&out_text).unwrap_or(0);
            continue;
        }
        break;
    }
    drop(lock);
    let why = why.or_else(|| (passed == 0).then(|| "`velt test` ran no tests".to_string()))?;
    let mode = if release { "release" } else { "debug" };
    let shard = shard.map_or_else(String::new, |(k, n)| format!(", shard {k} of {n}"));
    Some(format!(
        "packages/{} ({mode}){shard}: {why}\n{stdout}{stderr}",
        package.file_name().unwrap().to_string_lossy(),
    ))
}

/// `velt check` of each `tests/errors/<name>.velt` in `package`: the reports of those that
/// compiled, or whose errors miss a line of their `<name>.err`.
fn compile_errors(package: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(package.join("tests/errors")) else {
        return vec![];
    };
    let mut programs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .collect();
    programs.sort();
    let name = package.file_name().unwrap().to_string_lossy().into_owned();
    let mut failures = vec![];
    for program in programs {
        let file = program.file_name().unwrap().to_string_lossy().into_owned();
        let rel = format!("packages/{name}/tests/errors/{file}");
        let Ok(expected) = std::fs::read_to_string(program.with_extension("err")) else {
            failures.push(format!("{rel}: no .err beside it"));
            continue;
        };
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("check")
            .arg(format!("tests/errors/{file}"))
            .current_dir(package)
            .env_remove("CLICOLOR_FORCE")
            .env("NO_COLOR", "1")
            .output()
            .expect("run velt check");
        let stderr = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
        let missing: Vec<&str> = expected
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.is_empty() && !stderr.contains(l))
            .collect();
        if out.status.success() {
            failures.push(format!("{rel}: compiled, but must fail"));
        } else if !missing.is_empty() {
            failures.push(format!(
                "{rel}: missing errors:\n{}\n--- velt check said:\n{stderr}",
                missing.join("\n")
            ));
        }
    }
    failures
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

#[test]
fn the_summary_line_counts_passed_tests() {
    assert_eq!(
        passed_tests("test result: ok. 7 passed; 0 failed\n"),
        Some(7)
    );
    assert_eq!(
        passed_tests("test result: FAILED. 1 passed; 1 failed"),
        None
    );
}

#[test]
fn a_killed_run_names_the_files_it_had_not_reported() {
    let files = [
        "tests/a.test.velt",
        "tests/h2/a.test.velt",
        "tests/b.test.velt",
    ];
    let files = files.map(String::from);
    let stdout = "running C:\\repo\\packages\\p\\tests\\h2\\a.test.velt\nok test_x\n\
                  running tests/b.test.velt (cached)\n";
    assert_eq!(unreported(stdout, &files), ["tests/a.test.velt"]);
    assert_eq!(unreported("", &files).len(), 3);
}

#[test]
fn the_shards_take_every_file_once() {
    let files: Vec<String> = (0..23).map(|i| format!("t{i:02}")).collect();
    let mut taken: Vec<String> = (1..=8).flat_map(|k| shard_of(&files, (k, 8))).collect();
    taken.sort();
    assert_eq!(taken, files);
    assert_eq!(shard_of(&files, (2, 8)), ["t01", "t09", "t17"]);
    assert_eq!(shard_of(&files, (8, 8)), ["t07", "t15"]);
}

/// Runs the tests of package `name` (or its `shard`, [`shard_of`]) in a debug or `release` build,
/// unless the `VELT_PACKAGES` filter leaves it out.
fn package_passes(name: &str, release: bool, shard: Option<(usize, usize)>) {
    let root = root();
    let Some(package) = packages(&root).into_iter().find(|p| p.ends_with(name)) else {
        eprintln!("skipped (VELT_PACKAGES)");
        return;
    };
    let urls: &[&str] = match name {
        "postgres" => &["VELT_TEST_PG_URL"],
        "redis" => &["VELT_TEST_REDIS_URL", "VELT_TEST_REDISS_URL"],
        _ => &[],
    };
    for var in urls.iter().filter(|v| std::env::var_os(v).is_none()) {
        eprintln!("note: {var} is not set: the tests that need its server do nothing");
    }
    // A package's two builds, and its shards, start one after the other: they share its
    // `target/`, and the builds of its C libraries.
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    // Cargo makes it for the build; a machine that runs the tests of an archive doesn't have it.
    std::fs::create_dir_all(dir).expect("the directory of the package's lock");
    let lock = dir.join(format!("packages-{name}.lock"));
    let lock = std::fs::File::create(lock).expect("the package's lock");
    lock.lock().expect("lock the package");
    // Off Linux too when the ignored tests run (`--include-ignored`, the nightly's flake job): the
    // package has only its X11 backend, and no Xvfb is there to start.
    if name == "gui" && !cfg!(target_os = "linux") {
        eprintln!("skipped: packages/gui has only its X11 backend yet (Linux)");
        return;
    }
    let x = if name == "gui" {
        match xvfb::Xvfb::start() {
            Some(x) => Some(x),
            None => return,
        }
    } else {
        None
    };
    let display = x.as_ref().map(|x| x.display.as_str());
    if let Some(report) = run_tests(&package, release, shard, lock, display) {
        panic!("{report}");
    }
}

/// One test per package, `debug::<test>` (with the attributes given before it), and one of its
/// release build, `release::<test>`; `in k of n` makes the test shard `k` of `n` ([`shard_of`]).
macro_rules! package_tests {
    ($($(#[$attr:meta])* $test:ident = $name:literal $(in $k:literal of $n:literal)?),* $(,)?) => {
        mod debug {
            $(
                #[test]
                $(#[$attr])*
                fn $test() {
                    super::package_passes($name, false, None $(.or(Some(($k, $n))))?);
                }
            )*
        }
        mod release {
            $(
                #[test]
                #[ignore = "a release build of every test file: the nightly run has it"]
                fn $test() {
                    super::package_passes($name, true, None $(.or(Some(($k, $n))))?);
                }
            )*
        }
        /// The packages with tests here.
        const TESTED: &[&str] = &[$($name),*];
    };
}

package_tests! {
    cloudflare = "cloudflare",
    // X11 through GLFW for now; the macOS and Windows backends come later.
    #[cfg_attr(not(target_os = "linux"), ignore = "packages/gui has only its X11 backend yet")]
    gui = "gui",
    host_cloudflare = "host-cloudflare",
    http_server = "http-server",
    postgres = "postgres",
    redis = "redis",
    registry_conformance = "registry-conformance",
    registry_core = "registry-core",
    registry_server = "registry-server",
    // Its 23 test files take about 470 s one after another in a debug build on Linux, several
    // times that on Windows: eight shards, each well under the limit beside the other tests, and
    // only on Linux; elsewhere the nightly flake run has them (`-- --include-ignored`).
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_1 = "sqlite" in 1 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_2 = "sqlite" in 2 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_3 = "sqlite" in 3 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_4 = "sqlite" in 4 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_5 = "sqlite" in 5 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_6 = "sqlite" in 6 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_7 = "sqlite" in 7 of 8,
    #[cfg_attr(not(target_os = "linux"), ignore = "slow on Windows and macOS: the nightly run has it")]
    sqlite_8 = "sqlite" in 8 of 8,
    // Its files build and start the programs: many times as slow on Windows as elsewhere, where a
    // part of six took more than the limit. Of twelve, each has at most one of the slow files.
    velt_cli_1 = "velt-cli" in 1 of 12,
    velt_cli_2 = "velt-cli" in 2 of 12,
    velt_cli_3 = "velt-cli" in 3 of 12,
    velt_cli_4 = "velt-cli" in 4 of 12,
    velt_cli_5 = "velt-cli" in 5 of 12,
    velt_cli_6 = "velt-cli" in 6 of 12,
    velt_cli_7 = "velt-cli" in 7 of 12,
    velt_cli_8 = "velt-cli" in 8 of 12,
    velt_cli_9 = "velt-cli" in 9 of 12,
    velt_cli_10 = "velt-cli" in 10 of 12,
    velt_cli_11 = "velt-cli" in 11 of 12,
    velt_cli_12 = "velt-cli" in 12 of 12,
    velt_launcher = "velt-launcher",
    vpm_1 = "vpm" in 1 of 4,
    vpm_2 = "vpm" in 2 of 4,
    vpm_3 = "vpm" in 3 of 4,
    vpm_4 = "vpm" in 4 of 4,
    web = "web",
}

#[test]
fn every_package_has_its_tests_here() {
    for package in packages(&root()) {
        let name = package.file_name().unwrap().to_string_lossy();
        assert!(
            TESTED.contains(&&*name),
            "packages/{name} is missing in package_tests!"
        );
    }
}

/// The programs of each package that must not compile (`tests/errors/`) don't.
#[test]
fn every_package_rejects_its_error_programs() {
    let root = root();
    let failures: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = packages(&root)
            .into_iter()
            .map(|p| s.spawn(move || compile_errors(&p)))
            .collect();
        runs.into_iter()
            .flat_map(|r| {
                r.join()
                    .unwrap_or_else(|_| vec!["a test thread panicked".into()])
            })
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// A program that closes its Redis client ends (packages/redis): a reader task left waiting on the
/// socket has a pending read, which would keep the process alive forever after `main` returned. Against a stand-in
/// server on a local port that answers every command with `+PONG`, so it needs no Redis.
#[test]
fn a_closed_redis_client_lets_the_program_end() {
    let root = root();
    if !packages(&root).iter().any(|p| p.ends_with("redis")) {
        eprintln!("skipped (VELT_PACKAGES)");
        return;
    }
    let server = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in server.incoming() {
            let Ok(mut conn) = conn else { return };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                // One command per read: the client sends one PING and waits for its reply.
                while matches!(conn.read(&mut buf), Ok(n) if n > 0) {
                    if conn.write_all(b"+PONG\r\n").is_err() {
                        return;
                    }
                }
            });
        }
    });
    let tmp = test_dir::TestDir::new();
    let app = tmp.path().join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    let dep = root
        .join("packages/redis")
        .to_string_lossy()
        .replace('\\', "/");
    std::fs::write(
        app.join("package.velt"),
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"velt/db/redis\"],\n  dependencies: {{ \"velt/db/redis\": {{ path: \"{dep}\" }} }},\n}};\n"
        ),
    )
    .unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        format!(
            "import {{ connect }} from \"velt/db/redis\";\n\nasync function main() {{\n  const c = await connect(\"redis://127.0.0.1:{port}\");\n  console.log(await c.ping());\n  c.close();\n  console.log(\"closed\");\n}}\n"
        ),
    )
    .unwrap();
    // Built first (zig may build the package's C libraries), then run with a deadline.
    let exe = app.join(if cfg!(windows) { "app.exe" } else { "app" });
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "-o"])
        .arg(&exe)
        .arg("src/main.velt")
        .current_dir(&app)
        .output()
        .expect("run velt build");
    assert!(
        built.status.success(),
        "velt build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut child = no_window::command(&exe)
        .current_dir(&app)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("run the program");
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stdout = String::new();
    let _ = child.stdout.take().unwrap().read_to_string(&mut stdout);
    assert_eq!(stdout, "PONG\nclosed\n");
    let status = status.expect("the program did not end within 30 s of closing its client");
    assert!(status.success(), "{status}");
}
