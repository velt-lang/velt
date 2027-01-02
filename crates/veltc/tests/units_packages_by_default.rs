//! The unit of std with a program's packages, with nothing set (velt_sema `units::at`, veltc
//! `driver::units_background`, #7066): a program that depends on a listed package
//! (vpm `with_std.rs`), fetched from its repository, has the unit made by its builds and starts from
//! it. The other tests of such units name the packages (`VELT_UNITS_PACKAGES`), which the maker's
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
const PROGRAM: &str = r#"import { route } from "velt/net/http/server";
import { twice } from "other";

async function main() {
  await sleep(1);
  console.log(JSON.stringify([route("/a"), twice(2)]));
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

/// Where our packages are released; a [`build`] fetches it from a directory of the test's.
const OURS: &str = "https://github.com/velt-lang/velt";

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
    let path = dir.display().to_string().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}")
}

/// What a build of `app` says, once there is the memory for a maker: other tests' may have it.
fn build(app: &Path, home: &Path, ours: &str) -> String {
    let config = format!("[url \"{ours}\"]\n\tinsteadOf = {OURS}\n");
    put(&home.join("gitconfig"), &config);
    let start = Instant::now();
    loop {
        let o = unit_makers::at_work_under_load(&mut velt_cli::command())
            .args(["build", "src/main.velt", "-o", "app.out"])
            .current_dir(app)
            .env("VELT_HOME", home)
            .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
            .env("VELT_BUILD_CACHE", home.join("build-cache"))
            // A velt built for tests is no release.
            .env("VELT_UNITS_RELEASE", "v0.1.0")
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

/// With nothing set, the builds of a program make the unit with its listed package, and start from it.
/// A package that isn't listed is checked with the program, and keeps the listed one from nothing.
#[test]
fn a_listed_package_gets_into_the_unit_with_nothing_set() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let server = "export function route(path: string): string {\n  return `to ${path}`;\n}\n";
    let other = "export function twice(n: number): number {\n  return n * 2;\n}\n";
    let ours = repository(&dir.join("http-server"), "velt/net/http/server", server);
    let theirs = repository(&dir.join("other"), "other", other);
    let other = format!("other: {{ git: \"{theirs}\", branch: \"main\" }}");
    let (app, home) = (dir.join("app"), dir.join("home"));
    let depend = |server: &str| {
        let needs =
            format!(", dependencies: {{ \"velt/net/http/server\": {{ {server} }}, {other} }}");
        manifest(&app, "app", &needs);
        let _ = std::fs::remove_file(app.join("velt.lock.json"));
    };
    depend(&format!("git: \"{OURS}\", tag: \"v0.1.0\""));
    put(&app.join("src/main.velt"), PROGRAM);
    let units =
        velt_build_cache::Cache::new(&home.join("build-cache"), u64::MAX).own_dir("std-unit");
    let first = build(&app, &home, &ours);
    if first.contains("the machine has") {
        eprintln!("skipped: {first}");
        return;
    }
    assert!(first.contains(STARTED), "{first}");
    assert_eq!(made(&units, false).len(), 1, "std's unit");
    let second = build(&app, &home, &ours);
    assert!(
        second.contains(LACKS) && second.contains(STARTED),
        "{second}"
    );
    assert_eq!(made(&units, true).len(), 1, "the unit with the package");
    let third = build(&app, &home, &ours);
    assert!(third.contains("std's unit loaded from disk"), "{third}");
    assert!(
        !third.contains(LACKS) && !third.contains(STARTED),
        "{third}"
    );
    let exe = app.join("app.out");
    let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "[\"to /a\",4]");
    // The same files from a commit that is no release's, whose version is the last release's, and from
    // a repository that isn't ours: checked with the program, and none is made for them.
    for (server, why) in [
        (
            format!("git: \"{OURS}\", branch: \"main\""),
            "it is not at a release's tag",
        ),
        (
            format!("git: \"{OURS}\", tag: \"v0.0.9\""),
            "it is of another release than this velt",
        ),
        (
            format!("git: \"{ours}\", tag: \"v0.1.0\""),
            "it is from another repository",
        ),
    ] {
        depend(&server);
        let said = build(&app, &home, &ours);
        let kept_out = format!("`velt/net/http/server` is checked with the program: {why}");
        assert!(said.contains(&kept_out), "{said}");
        assert!(!said.contains(LACKS) && !said.contains(STARTED), "{said}");
        assert!(said.contains("std's unit loaded from disk"), "{said}");
    }
    unit_makers::ended(&home.join("build-cache"));
}
