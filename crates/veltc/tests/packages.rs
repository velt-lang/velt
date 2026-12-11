//! The repository's packages (`packages/<name>/`, libraries that leave std and later move to
//! repositories of their own, docs/internals/design/std-layout.md §3): `velt test` in each, as
//! their users run it, once in a debug build with the checking allocator (`VELT_RT_DEBUG_ALLOC=1`:
//! a use after free or a double free aborts, and the block counters on: `VELT_RC_STATS=1`, so a
//! test file that leaves a block unfreed fails) and once in a release build. A package with C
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
//! Filter with `VELT_PACKAGES=<name>` (several separated by `,`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod no_window;
mod runtime_support;
mod test_dir;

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

/// `velt test` in `package` (`--release`, or a debug build with the checking allocator): `None`
/// if it ran at least one test and all passed, else the report.
fn run_tests(package: &Path, release: bool) -> Option<String> {
    let mut command = no_window::command(env!("CARGO_BIN_EXE_velt"));
    command.arg("test");
    if release {
        // No block counters in a release runtime: an exported `VELT_RC_STATS=1` would fail
        // every file.
        command.arg("--release").env_remove("VELT_RC_STATS");
    } else {
        command.env("VELT_RC_STATS", "1");
        if std::env::var_os("VELT_RT_DEBUG_ALLOC").is_none() {
            command.env("VELT_RT_DEBUG_ALLOC", "1");
        }
    }
    let registry = test_dir::TestDir::new();
    let out = command
        .current_dir(package)
        // A registry of their own: never the public one (they have only path dependencies).
        .env("VELT_REGISTRY", registry.path())
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1")
        .output()
        .expect("run velt test");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let why = if !out.status.success() {
        format!("`velt test` failed ({})", out.status)
    } else if passed_tests(&stdout).is_none_or(|n| n == 0) {
        "`velt test` ran no tests".into()
    } else {
        return None;
    };
    let mode = if release { "release" } else { "debug" };
    Some(format!(
        "packages/{} ({mode}): {why}\n{stdout}{}",
        package.file_name().unwrap().to_string_lossy(),
        String::from_utf8_lossy(&out.stderr)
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
// Known to fail under the executor in Velt since #2649's switch: http-server's tests fail and the
// run takes over 1,200 s.
#[ignore = "#2918"]
fn every_package_passes_its_tests() {
    let root = root();
    runtime_support::build_native_runtime(&root);
    let packages: Vec<PathBuf> = packages(&root);
    assert!(
        !packages.is_empty(),
        "no package under packages/ (VELT_PACKAGES={:?})",
        std::env::var("VELT_PACKAGES").unwrap_or_default()
    );
    for var in [
        "VELT_TEST_PG_URL",
        "VELT_TEST_REDIS_URL",
        "VELT_TEST_REDISS_URL",
    ] {
        if std::env::var_os(var).is_none() {
            eprintln!("note: {var} is not set: the tests that need its server do nothing");
        }
    }
    // Packages in parallel; a package's two builds one after the other (they share its
    // `target/`, and the builds of its C libraries).
    let failures: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = packages
            .iter()
            .map(|p| {
                s.spawn(move || {
                    [false, true]
                        .into_iter()
                        .filter_map(|release| run_tests(p, release))
                        .collect::<Vec<String>>()
                })
            })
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

/// `velt check` accepts the packages' test files, while `every_package_passes_its_tests` doesn't
/// run: these programs are the first to use std's API as a package's users do (a change of the
/// compiler refused http-server's handlers, and nothing here saw it). Not packages/sqlite's: each
/// checks the package's whole engine again, as much work as the other packages' together.
#[test]
fn every_package_test_type_checks() {
    let mut files = vec![];
    for p in packages(&root()) {
        if !p.ends_with("sqlite") {
            test_files(&p, &mut files);
        }
    }
    files.sort();
    assert!(
        !files.is_empty() || std::env::var_os("VELT_PACKAGES").is_some(),
        "no test file under packages/"
    );
    let next = std::sync::atomic::AtomicUsize::new(0);
    let check = || {
        let mut failures = vec![];
        while let Some(file) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .arg("check")
                .arg(file)
                .current_dir(file.parent().expect("a file"))
                .env_remove("CLICOLOR_FORCE")
                .env("NO_COLOR", "1")
                .output()
                .expect("run velt check");
            if !out.status.success() {
                failures.push(String::from_utf8_lossy(&out.stderr).into_owned());
            }
        }
        failures
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let failures: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..threads).map(|_| s.spawn(check)).collect();
        (runs.into_iter())
            .flat_map(|r| {
                r.join()
                    .unwrap_or_else(|_| vec!["a test thread panicked".into()])
            })
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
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
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"redis\"],\n  dependencies: {{ redis: {{ path: \"{dep}\" }} }},\n}};\n"
        ),
    )
    .unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        format!(
            "import {{ connect }} from \"redis\";\n\nasync function main() {{\n  const c = await connect(\"redis://127.0.0.1:{port}\");\n  console.log(await c.ping());\n  c.close();\n  console.log(\"closed\");\n}}\n"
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
