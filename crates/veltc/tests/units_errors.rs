//! `velt check` of the goldens that don't compile, with `VELT_UNITS=auto` and std's unit in the
//! build cache: each ends, in time, with the errors a whole check has. A check that goes by the unit and
//! finds an error may have to begin again whole, and once chose the unit each time and never ended
//! (`driver::recover`, #7066).
//!
//! One golden in [`ONE_IN`]; `VELT_UNITS_ERRORS=all` checks every one.

mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ONE_IN: usize = 8;

/// How long one check may take: they take a second or two, a debug build's more on a busy machine.
const LIMIT: Duration = Duration::from_secs(120);

/// `velt` with `args` in the repository over the build cache of `dir`, `VELT_UNITS` as given: its
/// exit status and what it said, or `None` past [`LIMIT`]. `slot` names the file it says it in.
fn velt(
    dir: &Path,
    slot: usize,
    args: &[&str],
    units: Option<&str>,
) -> Option<(Option<i32>, String)> {
    let said = dir.join(format!("said-{slot}"));
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(goldens().join("../.."))
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS_SAY", "1")
        // One small program to warm with, and no clang: the rest of a warm-up takes minutes.
        .env("VELT_SHARE", dir.join("share"))
        .env("VELT_CLANG", dir.join("no-clang"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&said).unwrap());
    for v in ["VELT_UNITS", "VELT_UNITS_DISK", "VELT_UNITS_MAKE", "CI"] {
        cmd.env_remove(v);
    }
    let mut child = (cmd.envs(units.map(|u| ("VELT_UNITS", u))))
        .spawn()
        .unwrap();
    let until = Instant::now() + LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > until {
            child.kill().unwrap();
            child.wait().unwrap();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let text = String::from_utf8_lossy(&std::fs::read(&said).unwrap()).into_owned();
    Some((status.code(), text))
}

fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden")
}

/// The goldens that don't compile: those with the errors they give beside them.
fn failing() -> Vec<PathBuf> {
    let dir = goldens().join("lang/errors");
    let mut all: Vec<PathBuf> = (std::fs::read_dir(dir).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "velt") && p.with_extension("err").is_file())
        .collect();
    all.sort();
    all
}

#[test]
fn the_check_of_a_program_with_errors_ends_as_a_whole_one_does() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/hi.velt"), "console.log(1);\n").unwrap();
    let warm = velt(dir, 0, &["cache", "warm"], None);
    assert!(warm.as_ref().is_some_and(|w| w.0 == Some(0)), "{warm:?}");
    let every = std::env::var("VELT_UNITS_ERRORS").is_ok_and(|v| v == "all");
    let step = if every { 1 } else { ONE_IN };
    let mut programs: Vec<PathBuf> = failing().into_iter().step_by(step).collect();
    // Few of them load enough of std to go by the unit: one that does, with a syntax error, and
    // which never ended.
    let large = dir.join("dynamic_import_fetch.velt");
    let text =
        "async function f() {\n  await fetch(\"\");\n  await import(\"./x.velt\");\n}\nf();\n";
    std::fs::write(&large, text).unwrap();
    programs.push(large);
    assert!(programs.len() > 100, "{} programs", programs.len());
    let (next, by_unit) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let failed = Mutex::new(vec![]);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for slot in 0..threads {
            let (next, by_unit, failed, programs) = (&next, &by_unit, &failed, &programs);
            s.spawn(move || loop {
                let Some(p) = programs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    return;
                };
                let check = |units| velt(dir, slot, &["check", p.to_str().unwrap()], units);
                let (set, whole) = (check(Some("auto")), check(Some("off")));
                let loaded =
                    |s: &(Option<i32>, String)| s.1.contains("std's unit loaded from disk");
                if set.as_ref().is_some_and(loaded) {
                    by_unit.fetch_add(1, Ordering::Relaxed);
                }
                // What a check says of the unit is not of the program.
                let of_program = |s: Option<(Option<i32>, String)>| {
                    s.map(|(code, said)| {
                        let of_unit = |l: &&str| l.starts_with("velt-units:");
                        let lines: Vec<&str> = said.lines().filter(|l| !of_unit(l)).collect();
                        (code, lines.join("\n"))
                    })
                };
                let (set, whole) = (of_program(set), of_program(whole));
                if set.is_none() || set != whole {
                    let what = format!("{}: {set:#?}\nwhole: {whole:#?}", p.display());
                    failed.lock().unwrap().push(what);
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    let by_unit = by_unit.into_inner();
    eprintln!("{} programs, {by_unit} by the unit", programs.len());
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
    assert!(by_unit > 0, "none went by the unit");
}
