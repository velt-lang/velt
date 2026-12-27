//! The unit of std with a program's packages, with nothing set (velt_sema `units::at`, veltc
//! `driver::units_background`, #7066): a program that depends on packages fetched from their
//! repositories, whoever made them, has the unit made by its builds and starts from it. The other tests of such units name the packages (`VELT_UNITS_PACKAGES`), which the maker's
//! process would get too.

mod no_window;
mod test_dir;
mod unit_makers;
mod unit_turn;
mod velt_cli;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const STARTED: &str = "making the unit in the background";
const LACKS: &str = "no unit on disk with the program's packages";

/// A program with async code, whose debug build starts from std's unit.
const PROGRAM: &str = r#"import { near } from "near";
import { twice } from "other";
import { route } from "router";

async function main() {
  await sleep(1);
  console.log(JSON.stringify([route("/a"), twice(2), near(1)]));
}
"#;

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn manifest(dir: &Path, name: &str, rest: &str) {
    let text = format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{rest} }};\n");
    put(&dir.join("package.velt"), &text);
}

/// `git args` in `dir`.
fn git(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
}

/// A repository with the package `name`, tagged as a release has it: its address.
fn repository(dir: &Path, name: &str, code: &str) -> String {
    manifest(dir, name, "");
    put(&dir.join("src/lib.velt"), code);
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "-A"],
        &["commit", "-q", "-m", "all"],
        &["tag", "v0.1.0"],
        &["tag", "v0.0.9"],
    ] {
        git(dir, args);
    }
    let path = dir.display().to_string().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}")
}

/// What a build of `app` says, once there is the memory for a maker: other tests' may have it.
fn build(app: &Path, home: &Path) -> String {
    let start = Instant::now();
    loop {
        let o = unit_makers::at_work_under_load(&mut velt_cli::command())
            .args(["build", "src/main.velt", "-o", "app.out"])
            .current_dir(app)
            .env("VELT_HOME", home)
            .env("VELT_BUILD_CACHE", home.join("build-cache"))
            // In a cache of the test's own only when asked.
            .env("VELT_CACHE_WARM", "on")
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_BUILD_STAMP", "off")
            .env_remove("CI")
            .env_remove("VELT_UNITS")
            .env_remove("VELT_UNITS_DISK")
            .env_remove("VELT_UNITS_MAKE")
            .env_remove("VELT_UNITS_PACKAGES")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{said}");
        let lacks = said.contains("not made in the background") && said.contains("of memory");
        let never = said.contains("the machine has");
        if !lacks || never || start.elapsed() > Duration::from_secs(240) {
            return said;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The units in `units` with packages in them, or without, once the maker ended.
fn made(units: &Path, packages: bool) -> Vec<PathBuf> {
    let start = Instant::now();
    loop {
        let names = std::fs::read_dir(units).unwrap().flatten();
        let all: Vec<PathBuf> = names.map(|e| e.path()).collect();
        let of = |x: &str| -> Vec<PathBuf> {
            let named = |p: &&PathBuf| p.extension().is_some_and(|e| e == x);
            all.iter().filter(named).cloned().collect()
        };
        // Its mark goes, or says that it can't be made, when the maker ends. (Not asked by its lock:
        // a maker that finds the lock taken by this test would end.)
        if of("mark").iter().all(|m| is_refused(m)) {
            let mut units = of("unit");
            units.retain(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                name.contains('-') == packages
            });
            return units;
        }
        assert!(
            start.elapsed() < Duration::from_secs(240),
            "a maker goes on: {}",
            unit_makers::state(units)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn is_refused(mark: &Path) -> bool {
    std::fs::read_to_string(mark).is_ok_and(|t| t.starts_with("refused"))
}

/// With nothing set, the builds of a program make the unit with its fetched packages, and start from
/// it. A package whose files can be edited is checked with the program, and keeps the others from
/// nothing.
#[test]
fn a_fetched_package_gets_into_the_unit_with_nothing_set() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let route = "export function route(path: string): string {\n  return `to ${path}`;\n}\n";
    let twice = "export function twice(n: number): number {\n  return n * 2;\n}\n";
    let near = "export function near(n: number): number {\n  return n + 1;\n}\n";
    let router = repository(&dir.join("router"), "router", route);
    let other = repository(&dir.join("other"), "other", twice);
    manifest(&dir.join("near"), "near", "");
    put(&dir.join("near/src/lib.velt"), near);
    let (app, home) = (dir.join("app"), dir.join("home"));
    let depend = |how: &str| {
        let router = format!("router: {{ git: \"{router}\", {how} }}");
        let rest = format!(
            "other: {{ git: \"{other}\", branch: \"main\" }}, near: {{ path: \"../near\" }}"
        );
        manifest(
            &app,
            "app",
            &format!(", dependencies: {{ {router}, {rest} }}"),
        );
        let _ = std::fs::remove_file(app.join("velt.lock.json"));
    };
    depend("tag: \"v0.1.0\"");
    put(&app.join("src/main.velt"), PROGRAM);
    let units =
        velt_build_cache::Cache::new(&home.join("build-cache"), u64::MAX).own_dir("std-unit");
    let first = build(&app, &home);
    if first.contains("the machine has") {
        eprintln!("skipped: {first}");
        return;
    }
    assert!(first.contains(STARTED), "{first}");
    assert_eq!(made(&units, false).len(), 1, "std's unit");
    let second = build(&app, &home);
    assert!(
        second.contains(LACKS) && second.contains(STARTED),
        "{second}"
    );
    assert_eq!(made(&units, true).len(), 1, "the unit with the packages");
    let served = |said: &str| {
        assert!(said.contains("std's unit loaded from disk"), "{said}");
        assert!(!said.contains(LACKS) && !said.contains(STARTED), "{said}");
        let why = "`near` is checked with the program: its files can be edited";
        assert!(said.contains(why), "{said}");
        assert_eq!(
            said.matches("is checked with the program").count(),
            1,
            "{said}"
        );
    };
    served(&build(&app, &home));
    let exe = app.join("app.out");
    let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "[\"to /a\",4,2]");
    // The same files under another tag, and from a branch: the unit is of the code.
    for how in ["tag: \"v0.0.9\"", "branch: \"main\""] {
        depend(how);
        served(&build(&app, &home));
    }
    // The branch has moved on under the same version: another unit, and what the new code does.
    put(
        &dir.join("router/src/lib.velt"),
        &route.replace("to ${", "on to ${"),
    );
    git(&dir.join("router"), &["commit", "-q", "-a", "-m", "on"]);
    depend("branch: \"main\"");
    let moved = build(&app, &home);
    assert!(moved.contains(LACKS) && moved.contains(STARTED), "{moved}");
    assert_eq!(made(&units, true).len(), 2, "a unit for each code");
    served(&build(&app, &home));
    let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&o.stdout).trim(),
        "[\"on to /a\",4,2]"
    );
}
