//! What velt makes in the background goes on when the command has ended, also where the command is what a
//! user runs: the launcher, which runs the toolchain's `velt`, which runs the compiler. On Windows
//! each of the two ends all that is in its job object with itself (packages/vpm `exec_win32.velt`),
//! which the makers leave (veltc `commands::warm::spawn_detached`).

mod installed;
mod no_window;
mod test_dir;
mod unit_makers;
mod unit_turn;
mod velt_cli;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SUFFIX: &str = std::env::consts::EXE_SUFFIX;

/// An installation under `root`: the launcher and one toolchain, linked as `dev`. `None` without
/// the runtime library.
fn install(root: &Path) -> Option<PathBuf> {
    let prefix = installed::install(root)?;
    let velt = prefix.join("bin").join(format!("velt{SUFFIX}"));
    std::fs::copy(velt_cli::program(), velt).unwrap();
    // One small program to warm with: the rest of a warm-up takes minutes.
    let warm = prefix.join("share/velt/warm");
    std::fs::create_dir_all(&warm).unwrap();
    std::fs::write(warm.join("hi.velt"), "console.log(1);\n").unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("links")).unwrap();
    std::fs::write(root.join("links/dev"), prefix.display().to_string()).unwrap();
    let launcher = root.join("bin").join(format!("velt{SUFFIX}"));
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/velt-launcher");
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "src/main.velt", "-o"])
        .arg(&launcher)
        .current_dir(package)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    Some(launcher)
}

/// The launcher in `dir`, with a build cache of its own, `cache`.
fn velt(launcher: &Path, dir: &Path, cache: &Path, args: &[&str]) -> Command {
    let mut cmd = no_window::command(launcher.to_str().unwrap());
    unit_makers::at_work_under_load(&mut cmd)
        .args(args)
        .current_dir(dir)
        .env("VELT_TOOLCHAIN", "dev")
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", cache)
        .env("VELT_CACHE_WARM", "on")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_CLANG", dir.join("no-clang"));
    for name in [
        "CI",
        "VELT_CLI",
        "VELT_COMPILER",
        "VELT_LAUNCHER",
        "VELT_LAUNCHER_HOPS",
        "VELT_SHARE",
        "VELT_STD",
        "VELT_SUPPORT_LIB",
        "VELT_UNITS",
        "VELT_UNITS_DISK",
        "VELT_UNITS_MAKE",
        "VELT_UNITS_PACKAGES",
    ] {
        cmd.env_remove(name);
    }
    cmd
}

/// Waits for std's unit in `cache`, which the command that started its maker, long ended, did not
/// wait for, and for the end of the maker, which works in `cache`.
fn made(cache: &Path) {
    let units = velt_build_cache::Cache::new(cache, u64::MAX).own_dir("std-unit");
    let start = Instant::now();
    loop {
        let all = std::fs::read_dir(&units).into_iter().flatten().flatten();
        let there = (all.map(|e| e.path())).any(|p| p.extension().is_some_and(|x| x == "unit"));
        if there
            && std::fs::File::open(units.join("making.lock")).is_ok_and(|f| f.try_lock().is_ok())
        {
            return;
        }
        // timing: a limit on a maker that never ends, which only one that was ended reaches.
        assert!(
            start.elapsed() < Duration::from_secs(240),
            "no unit was made: {}",
            unit_makers::state(&units)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What `cmd` says on standard error.
fn said(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{text}");
    text
}

#[test]
fn a_unit_s_maker_outlives_the_launcher_s_build() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(launcher) = install(dir) else { return };
    let program = "async function main() {\n  await sleep(1);\n  console.log(3);\n}\n";
    std::fs::write(dir.join("main.velt"), program).unwrap();
    let cache = dir.join("cache");
    let start = Instant::now();
    loop {
        let args = ["build", "main.velt", "-o", "main.out"];
        // For a program this small one is made only when asked.
        let said = said(velt(&launcher, dir, &cache, &args).env("VELT_UNITS", "always"));
        if said.contains("making the unit in the background") {
            break;
        }
        // The other tests' makers may have the memory for a while, or the machine too little for any.
        assert!(said.contains("of memory"), "{said}");
        if said.contains("the machine has") {
            eprintln!("skipped: {said}");
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(240), "{said}");
        std::thread::sleep(Duration::from_secs(1));
    }
    made(&cache);
}

#[test]
fn a_warm_up_in_the_background_outlives_the_launcher() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(launcher) = install(dir) else { return };
    let cache = dir.join("cache");
    let args = ["cache", "warm", "--background"];
    // It waits for std's unit, which nobody makes here, and has the lock of its own by then: a second
    // warm-up never overtakes it.
    let units = velt_build_cache::Cache::new(&cache, u64::MAX);
    let units = units.own_dir_for_write("std-unit").unwrap();
    let making = std::fs::File::create(units.join("making.lock")).unwrap();
    making.lock().unwrap();
    let said = said(&mut velt(&launcher, dir, &cache, &args));
    assert!(said.contains("in the background"), "{said}");
    let start = Instant::now();
    while !unit_makers::warms(&cache) {
        assert!(start.elapsed() < Duration::from_secs(60), "no lock");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(making);
    made(&cache);
    // The rest of it goes on in the test's directory: a second warm-up says when it has ended.
    let start = Instant::now();
    loop {
        let args = ["cache", "warm"];
        let said = velt(&launcher, dir, &cache, &args).output().unwrap();
        let text = String::from_utf8_lossy(&said.stderr);
        if text.contains("warm for this velt already") {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(240), "{text}");
    }
}
