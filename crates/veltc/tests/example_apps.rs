//! `velt test` for every example application: each `examples/apps/<app>/` with a `tests/` directory
//! is copied to a temporary directory (so its build output stays out of the source tree), at the
//! same place relative to the repository's `packages/` (which apps depend on by path, `{ path:
//! "../../../packages/http-server" }`), and its tests must pass, with an unchanged lock file
//! (`--locked`); an app where no test ran fails too. The apps' `demo.velt` programs run as goldens;
//! this covers their `*.test.velt` files.
//!
//! The apps that open windows ([`WINDOWED`]) run on Linux only, against an X server of their own
//! (`Xvfb`, crates/veltc/tests/xvfb), as packages/gui's own tests do.
//!
//! Every app's programs are checked too (`velt check`), also those of an app without tests, and those
//! its tests don't reach; those of an app that opens windows on Linux only here as well.
//!
//! Filter with `VELT_EXAMPLE_APPS=<name>` (several separated by `,`).

use std::path::{Path, PathBuf};

mod no_window;
mod test_dir;
mod xvfb;

/// The apps that open windows (packages/gui, whose only backend yet is X11).
const WINDOWED: &[&str] = &["counter-window"];

/// The programs that import npm packages, which are not in the repository: checked where they are
/// installed (`node_modules` beside the app's `package.json`).
const NEEDS_NPM: &[&str] = &[
    "sigx-fullstack/server/main.velt",
    "sigx-ssr/app/src/server.velt",
];

/// The names of the files that are programs.
const PROGRAMS: &[&str] = &["main.velt", "server.velt", "demo.velt"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// Does the app `name` build on this system ([`WINDOWED`])?
fn builds_here(name: &str) -> bool {
    cfg!(target_os = "linux") || !WINDOWED.contains(&name)
}

/// The apps with tests, sorted, after the `VELT_EXAMPLE_APPS` filter.
fn apps(root: &Path) -> Vec<PathBuf> {
    let filter = std::env::var("VELT_EXAMPLE_APPS").unwrap_or_default();
    let wanted = |name: &str| filter.is_empty() || filter.split(',').any(|f| f.trim() == name);
    let mut apps: Vec<PathBuf> = std::fs::read_dir(root.join("examples/apps"))
        .expect("examples/apps")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("tests").is_dir() && p.join("package.velt").is_file())
        .filter(|p| wanted(&p.file_name().unwrap().to_string_lossy()))
        .filter(|p| builds_here(&p.file_name().unwrap().to_string_lossy()))
        .collect();
    apps.sort();
    apps
}

/// Copies an app's sources: everything but build output (`target/`).
fn copy_app(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        if name == "target" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy_app(&path, &to.join(&name));
        } else {
            std::fs::copy(&path, to.join(&name)).unwrap();
        }
    }
}

/// `<tmp>/packages`: the repository's packages, where an app's path dependencies
/// (`../../../packages/<name>`) find them from its copy in `<tmp>/examples/apps/<app>`. A link:
/// `velt` builds a linked package's native library where the package really is, in its own
/// `target/`, so it is built once for every run. Where links cannot be made (Windows without the
/// privilege), a copy, with the crates its native crates depend on by path (`crates/`).
fn link_packages(root: &Path, tmp: &Path) {
    let (from, to) = (root.join("packages"), tmp.join("packages"));
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&from, &to).is_ok();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_dir(&from, &to).is_ok();
    if !linked {
        copy_app(&from, &to);
        copy_app(&root.join("crates"), &tmp.join("crates"));
    }
}

/// `velt test --locked` in a copy of `app`: `None` if it ran at least one test and all passed,
/// else the report.
fn run_tests(app: &Path) -> Option<String> {
    let name = app.file_name().unwrap().to_string_lossy().into_owned();
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path().join("examples/apps").join(&name);
    copy_app(app, &dir);
    link_packages(&root(), tmp.path());
    let x = if WINDOWED.contains(&name.as_str()) {
        // Without Xvfb (outside CI) the app is skipped.
        Some(xvfb::Xvfb::start()?)
    } else {
        None
    };
    let mut command = no_window::command(env!("CARGO_BIN_EXE_velt"));
    if let Some(x) = &x {
        command.env("DISPLAY", &x.display);
    }
    // counter-window builds GLFW with the pinned zig, which this compiler doesn't download: the
    // machine's, as the app's own home has none.
    let home = vpm::locations::velt_home().expect("a home directory");
    if let Some(zig) = velt_toolchain::zig::installed(&home) {
        command.env("VELT_ZIG", zig);
    }
    let out = command
        .args(["test", "--locked"])
        .current_dir(&dir)
        .env("VELT_HOME", tmp.path().join("home"))
        .env("VELT_REGISTRY", tmp.path().join("home").join("registry"))
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1")
        .output()
        .expect("run velt test");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let why = if !out.status.success() {
        format!("`velt test` failed ({})", out.status)
    } else if passed_tests(&stdout).is_none_or(|n| n == 0) {
        "`velt test` ran no tests (no `test result: ok. N passed; 0 failed` with N > 0)".into()
    } else {
        return None;
    };
    Some(format!(
        "examples/apps/{name}: {why}\n{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    ))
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

/// The report for an app whose test thread panicked.
fn panicked(app: &Path, payload: Box<dyn std::any::Any + Send>) -> String {
    let msg = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("(no message)");
    format!(
        "examples/apps/{}: the test thread panicked: {msg}",
        app.file_name().unwrap().to_string_lossy()
    )
}

#[test]
fn the_summary_line_counts_passed_tests() {
    assert_eq!(
        passed_tests("x\n\ntest result: ok. 7 passed; 0 failed\n"),
        Some(7)
    );
    assert_eq!(passed_tests("test result: ok. 0 passed; 0 failed"), Some(0));
    assert_eq!(
        passed_tests("test result: FAILED. 1 passed; 1 failed"),
        None
    );
    assert_eq!(passed_tests("no test files found\n"), None);
}

#[test]
fn every_example_app_passes_its_tests() {
    let root = root();
    let apps = apps(&root);
    match std::env::var("VELT_EXAMPLE_APPS") {
        Ok(filter) if !filter.is_empty() => assert!(
            !apps.is_empty(),
            "VELT_EXAMPLE_APPS={filter} matches no app with tests under examples/apps"
        ),
        _ => assert!(!apps.is_empty(), "no app with tests under examples/apps"),
    }
    let failures: Vec<String> = std::thread::scope(|s| {
        let runs: Vec<_> = apps
            .iter()
            .map(|app| (app, s.spawn(move || run_tests(app))))
            .collect();
        runs.into_iter()
            .filter_map(|(app, r)| r.join().unwrap_or_else(|p| Some(panicked(app, p))))
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The programs under `dir`, but for tests, what is installed and what is built.
fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        if entry.file_type().unwrap().is_dir() {
            if !["tests", "node_modules", "target"].contains(&&*name) {
                programs(&path, out);
            }
        } else if PROGRAMS.contains(&&*name) {
            out.push(path);
        }
    }
}

/// `velt check` of `program`: `None` if it passes, else the report.
fn check(program: &Path, shown: &str) -> Option<String> {
    let home = test_dir::TestDir::new();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(program)
        .env("VELT_HOME", home.path())
        .env("VELT_REGISTRY", home.path().join("registry"))
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1")
        .output()
        .expect("run velt check");
    let said = String::from_utf8_lossy(&out.stderr);
    (!out.status.success()).then(|| format!("examples/apps/{shown}: `velt check` failed\n{said}"))
}

/// A program no test imports would break unseen, as the command of `vindex` did.
#[test]
fn every_example_app_s_programs_check() {
    let dir = root().join("examples/apps");
    let filter = std::env::var("VELT_EXAMPLE_APPS").unwrap_or_default();
    let mut all = vec![];
    for app in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = app.file_name().to_string_lossy().into_owned();
        if !app.path().is_dir()
            || !builds_here(&name)
            || !(filter.is_empty() || filter.split(',').any(|f| f.trim() == name))
        {
            continue;
        }
        let before = all.len();
        programs(&app.path(), &mut all);
        assert!(
            all.len() > before,
            "examples/apps/{name} has no program ({PROGRAMS:?})"
        );
    }
    let shown = |p: &Path| {
        let p = p.strip_prefix(&dir).unwrap();
        p.to_string_lossy().replace('\\', "/")
    };
    all.retain(|p| {
        let of = shown(p);
        let installed =
            (p.ancestors().take_while(|a| *a != dir)).any(|a| a.join("node_modules").is_dir());
        installed || !NEEDS_NPM.contains(&of.as_str())
    });
    all.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(vec![]);
    // A few at a time: each takes some hundred megabytes in a debug compiler.
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(p) = all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    if let Some(why) = check(p, &shown(p)) {
                        failures.lock().unwrap().push(why);
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
