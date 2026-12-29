//! What a body from std's unit lends is what the same body lends in a whole build. The unit is made
//! before the program is known, which may override what the body calls and replace what it holds
//! (velt_sema `ownership/by_program.rs`): where a whole build keeps a value by a share or a copy of its
//! own, so must the unit. It may keep more, which costs a count and changes nothing else.
//!
//! The goldens in [`ALWAYS`] are compared with every test run. The rest is long:
//! `VELT_UNITS_SHARD=<i>/<n>` with `--ignored` compares every n-th golden from the i-th on (1-based).
//! Needs a compiler that knows which functions a program reaches (a debug build).

mod no_window;
mod test_dir;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Programs that reach much of std, override its methods or replace what it iterates over.
const ALWAYS: [&str; 9] = [
    "lang/for_each_stores_a_closure.velt",
    "lang/jsx_automatic_runtime.velt",
    "lang/jsx_host_spread_any.velt",
    "lang/jsx_host_spread_keys.velt",
    "std/map_set_live_iterators.velt",
    "std/fs_line_reads.velt",
    "std/http_server/handler_weakmap_any.velt",
    "std/json_stringify_view_subclass.velt",
    "std/url_subclass.velt",
];

/// Per function of std's: how often it keeps a value, how many it takes over from its callers, and how
/// many of its variables and loops hold nothing (`VELT_STD_KEEPS`), for each function of the name in
/// order.
type Keeps = HashMap<String, Vec<(usize, usize, usize)>>;

/// The functions of std whose `catch` takes any error in the unit (velt_sema `throws::open_catches`), as
/// making it says. Whole it may be a union of the errors found, and reading a field of that takes a share in
/// each member's branch, where one of an `Error` that lives on is only borrowed: these may keep fewer. That
/// they keep enough is seen in a run (`units_open_catches`).
fn any_error(dir: &Path, disk: &Path) -> HashSet<String> {
    std::fs::write(dir.join("hi.velt"), "console.log(1);\n").unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir", "hi.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let name = |l: &str| {
        Some(
            l.split_once("a catch of any error: `")?
                .1
                .trim_end_matches('`')
                .into(),
        )
    };
    said.lines().filter_map(name).collect()
}

/// Builds `file` with `VELT_UNITS=<units>`: its [`Keeps`], or what the build reported.
fn keeps(file: &Path, units: &str, dir: &Path, disk: &Path) -> Result<Keeps, String> {
    let lines = dir.join(format!("{units}.keeps"));
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir"])
        .arg(file.file_name().unwrap())
        .current_dir(file.parent().unwrap())
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_STD_KEEPS", &lines)
        .output()
        .unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let mut found = Keeps::new();
    for line in std::fs::read_to_string(&lines).unwrap().lines() {
        let mut parts = line.split('\t');
        let name = parts.next().unwrap().to_string();
        let mut number = || parts.next().unwrap().parse().unwrap();
        found
            .entry(name)
            .or_default()
            .push((number(), number(), number()));
    }
    std::fs::remove_file(&lines).unwrap();
    Ok(found)
}

/// The functions of `unit` that lend more than in `whole`, or keep a value less and don't take it over
/// instead: a parameter the unit's method owns and an overridden one only borrows is kept by the caller.
/// Those `fewer` may keep less.
fn lent(whole: &Keeps, unit: &Keeps, fewer: &HashSet<String>) -> Vec<String> {
    let mut out = vec![];
    for (name, all) in whole {
        let with = unit.get(name).into_iter().flatten();
        for (&(kept, taken, lent), &(by_unit, over, more)) in all.iter().zip(with) {
            if more > lent {
                out.push(format!("{name} lends {more} by the unit, {lent} whole"));
            }
            if by_unit < kept && over <= taken && !fewer.contains(name) {
                out.push(format!("{name} keeps {by_unit} by the unit, {kept} whole"));
            }
        }
    }
    out.sort();
    out
}

/// Compares `files`; at least `built` of them must build.
fn compare(files: &[PathBuf], built: usize) {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("unit");
    let fewer = any_error(dir.path(), &disk);
    assert!(!fewer.is_empty(), "the unit was made with none");
    let (next, both, wrong) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(vec![]));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|s| {
        for t in 0..threads.min(files.len()) {
            let work = dir.path().join(format!("work{t}"));
            std::fs::create_dir_all(&work).unwrap();
            let (next, both, wrong, disk, fewer) = (&next, &both, &wrong, &disk, &fewer);
            s.spawn(move || loop {
                let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    return;
                };
                let (whole, unit) = (
                    keeps(file, "off", &work, disk),
                    keeps(file, "2", &work, disk),
                );
                let found = match (whole, unit) {
                    (Ok(whole), Ok(unit)) => {
                        both.fetch_add(1, Ordering::Relaxed);
                        lent(&whole, &unit, fewer)
                    }
                    (Err(_), Err(_)) => vec![],
                    (Ok(_), Err(e)) => vec![format!("refused by the unit only: {e}")],
                    (Err(e), Ok(_)) => vec![format!("refused by the whole check only: {e}")],
                };
                if !found.is_empty() {
                    let text = format!("{}:\n  {}", file.display(), found.join("\n  "));
                    eprintln!("{text}");
                    wrong.lock().unwrap().push(text);
                }
            });
        }
    });
    let (wrong, both) = (wrong.into_inner().unwrap(), both.into_inner());
    eprintln!(
        "{} files, {both} built both ways, {} differ",
        files.len(),
        wrong.len()
    );
    assert!(
        both >= built,
        "only {both} of {} programs built",
        files.len()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden")
}

#[test]
fn std_s_unit_lends_nothing_a_whole_build_keeps() {
    let files: Vec<PathBuf> = ALWAYS.iter().map(|f| goldens().join(f)).collect();
    compare(&files, files.len());
}

#[test]
fn a_value_kept_less_is_found() {
    let of = |n| Keeps::from([("std/a::f".to_string(), vec![n])]);
    let none = HashSet::new();
    assert_eq!(lent(&of((2, 0, 0)), &of((1, 0, 0)), &none).len(), 1);
    assert_eq!(lent(&of((1, 0, 0)), &of((1, 0, 1)), &none).len(), 1);
    assert!(lent(&of((1, 0, 1)), &of((2, 0, 0)), &none).is_empty());
    // Taken over from the caller, which keeps it.
    assert!(lent(&of((1, 0, 0)), &of((0, 1, 0)), &none).is_empty());
    // One whose `catch` takes any error in the unit: it may keep less, and lends no more all the same.
    let any = HashSet::from(["std/a::f".to_string()]);
    assert!(lent(&of((2, 0, 0)), &of((1, 0, 0)), &any).is_empty());
    assert_eq!(lent(&of((1, 0, 0)), &of((1, 0, 1)), &any).len(), 1);
}

fn all(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        if path.is_dir() {
            if name != "errors" {
                all(&path, out);
            }
        } else if name.ends_with(".velt") && !name.starts_with('_') {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "builds every golden of its shard twice (`VELT_UNITS_SHARD=<i>/<n>`)"]
fn std_s_unit_lends_nothing_in_any_golden() {
    let mut files = vec![];
    all(&goldens(), &mut files);
    files.sort();
    assert!(files.len() > 1000, "{} goldens", files.len());
    if let Ok(spec) = std::env::var("VELT_UNITS_SHARD") {
        let parts = spec.split_once('/').and_then(|(i, n)| {
            let (i, n) = (i.parse::<usize>().ok()?, n.parse::<usize>().ok()?);
            (1..=n).contains(&i).then_some((i, n))
        });
        let (i, n) = parts.unwrap_or_else(|| panic!("VELT_UNITS_SHARD is <i>/<n>, not `{spec}`"));
        files = files.into_iter().skip(i - 1).step_by(n).collect();
    }
    compare(&files, files.len() / 2);
}
