//! A program built by units runs the code a whole-program build of it runs: no call is direct where
//! the whole build goes through a table, no promise about a parameter is made that the whole build
//! doesn't make (`units_code/compare.rs`), and it prints the same (#7066). std's unit is checked
//! before the program exists, so an answer about the whole program that it settles alone shows here,
//! also where no output does: `Set.union` promised not to change a set of the program's own whose
//! `has` counts its calls, and printed the right set.
//!
//! The programs of `units_code/programs` have methods, traps and callbacks that change what std was
//! given. With them go a few goldens; `VELT_UNITS_CODE=all` takes every golden of `lang` and `std`
//! that overrides, implements or wraps something, and `VELT_UNITS_CODE=<text>` those whose path has
//! it.

#[path = "units_code/compare.rs"]
mod compare;
mod no_window;
#[path = "units_code/shapes.rs"]
mod shapes;
mod test_dir;

use compare::Vir;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Goldens for every run: a proxy, overrides of std's classes, iterables, a cast, frozen values.
const GOLDENS: [&str; 10] = [
    "lang/error_cause",
    "lang/instanceof_class_chains",
    "lang/operators_index",
    "lang/protected_members",
    "lang/proxy_callable",
    "lang/proxy_text",
    "lang/part_replaced_to_json_inner",
    "lang/union_classes",
    "std/set_map_return_this",
    "std/json_own_tojson_throws_to_caller",
];

/// Glue for values held as `any` that by units leaves out a test the whole build makes, by golden and
/// the start of its symbol. Not explained yet: whether a function may be behind a wrapper. No program
/// was found that prints something else for it.
const OPEN: [(&str, &str); 1] = [("cycle_through_any_proxy", "_Gany")];

/// What a golden of `VELT_UNITS_CODE=all` has at least one of.
const KINDS: [&str; 7] = [
    "extends ",
    "implements ",
    "new Proxy",
    "toJSON",
    "override ",
    "valueOf",
    "[Symbol.",
];

fn velt(dir: &Path, args: &[&str], units: Option<&Path>) -> (String, String, bool) {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_DEBUG_ALLOC", "1")
        .env_remove("VELT_UNITS_PACKAGES");
    match units {
        Some(kept) => cmd
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", kept)
            .env("VELT_UNITS_MAKE", "1"),
        None => cmd.env_remove("VELT_UNITS"),
    };
    let out = cmd.output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8_lossy(&b).into_owned();
    (text(out.stdout), text(out.stderr), out.status.success())
}

/// What `said` says besides what checks by units say of themselves.
fn without_units(said: &str) -> String {
    let own = |l: &&str| !l.starts_with("velt-units");
    said.lines().filter(own).collect::<Vec<_>>().join("\n")
}

/// How the comparison of one program ended.
enum Compared {
    /// The faults, and how many calls units leave open that the whole build doesn't.
    Code(Vec<String>, usize),
    /// It doesn't build, or not by units: nothing to compare.
    Not,
}

fn compare(file: &Path, units: &Path) -> Compared {
    let (dir, name) = (file.parent().unwrap(), file.file_name().unwrap());
    let args = ["build", "--emit", "vir", name.to_str().unwrap()];
    let (whole, _, built) = velt(dir, &args, None);
    let (by_units, said, too) = velt(dir, &args, Some(units));
    if !built || !too || said.contains("built whole-program") || said.contains("can't serve") {
        return Compared::Not;
    }
    let (whole, by_units) = (Vir::of(&whole), Vir::of(&by_units));
    assert!(
        whole.fns.len() > 100,
        "{}: no code to compare",
        file.display()
    );
    let mut faults = by_units.faults(&whole);
    let stem = file.file_stem().unwrap().to_str().unwrap();
    faults.retain(|f| {
        !OPEN
            .iter()
            .any(|(golden, start)| *golden == stem && f.starts_with(start))
    });
    Compared::Code(faults, by_units.more_open(&whole))
}

/// `f` of each of `all`, on every core.
fn on_every_core<T: Sync>(all: &[T], f: impl Fn(&T) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            s.spawn(|| {
                while let Some(one) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                    f(one);
                }
            });
        }
    });
}

/// A directory with std's unit, made by the check of a small program.
fn with_unit() -> test_dir::TestDir {
    let units = test_dir::TestDir::new();
    std::fs::write(units.path().join("warm.velt"), "console.log(1);\n").unwrap();
    velt(units.path(), &["check", "warm.velt"], Some(units.path()));
    units
}

/// Compares `files` on every core; the faults of all, and how many had code to compare.
fn compare_all(files: &[PathBuf]) -> (Vec<String>, usize) {
    let units = with_unit();
    let (open, compared) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let faults = Mutex::new(vec![]);
    on_every_core(files, |file| {
        let Compared::Code(found, more) = compare(file, units.path()) else {
            return;
        };
        compared.fetch_add(1, Ordering::Relaxed);
        open.fetch_add(more, Ordering::Relaxed);
        let found = found
            .into_iter()
            .map(|f| format!("{}: {f}", file.display()));
        faults.lock().unwrap().extend(found);
    });
    let compared = compared.into_inner();
    // Right, and slower: a jump of it is worth a look.
    let open = open.into_inner();
    println!("units-code: {compared} programs, {open} calls more through a value by units");
    (faults.into_inner().unwrap(), compared)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn programs() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/units_code/programs");
    let mut all: Vec<PathBuf> = (std::fs::read_dir(dir).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .collect();
    all.sort();
    all
}

/// The goldens asked for by `VELT_UNITS_CODE`, or the few of every run.
fn goldens() -> Vec<PathBuf> {
    let goldens = root().join("tests/golden");
    let Some(asked) = std::env::var("VELT_UNITS_CODE")
        .ok()
        .filter(|a| !a.is_empty())
    else {
        let file = |g: &str| goldens.join(format!("{g}.velt"));
        return GOLDENS.into_iter().map(file).collect();
    };
    let mut all = vec![];
    for dir in ["lang", "std"] {
        for e in std::fs::read_dir(goldens.join(dir)).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_none_or(|e| e != "velt") {
                continue;
            }
            let of_kind = || {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                KINDS.iter().any(|k| text.contains(k))
            };
            let slashed = path.to_string_lossy().replace('\\', "/");
            if if asked == "all" {
                of_kind()
            } else {
                slashed.contains(&asked)
            } {
                all.push(path);
            }
        }
    }
    all.sort();
    all
}

#[test]
fn no_code_by_units_is_more_closed_than_the_whole_builds() {
    let own = programs();
    let (faults, compared) = compare_all(&[own.clone(), goldens()].concat());
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    assert!(
        compared >= own.len(),
        "only {compared} programs had code to compare"
    );
}

/// The programs print what a whole-program build of them prints, which is what their `.out` says.
#[test]
fn the_programs_print_the_same_by_units() {
    let units = test_dir::TestDir::new();
    for file in programs() {
        let (dir, name) = (file.parent().unwrap(), file.file_name().unwrap());
        let args = ["run", name.to_str().unwrap()];
        let want = std::fs::read_to_string(file.with_extension("out")).unwrap();
        let want = want.replace("\r\n", "\n");
        for by in [None, Some(units.path())] {
            let (out, said, _) = velt(dir, &args, by);
            let said = without_units(&said);
            assert_eq!(
                (out, said.as_str()),
                (want.clone(), ""),
                "{} {by:?}",
                file.display()
            );
        }
    }
}

/// What a program does with the objects of a type std has too counts by units as for a type of its
/// own (`units_code/shapes.rs`): every program prints what its whole-program build prints. A few of
/// them in every run, and all with `VELT_UNITS_CODE=all`; `VELT_UNITS_CODE_KEEP=<dir>` writes them
/// there.
#[test]
fn a_type_std_has_too_is_the_programs_own() {
    let all = std::env::var("VELT_UNITS_CODE").is_ok_and(|a| a == "all");
    let programs = shapes::programs(!all);
    let units = with_unit();
    let dir = test_dir::TestDir::new();
    let keep = std::env::var_os("VELT_UNITS_CODE_KEEP").map(PathBuf::from);
    let (wrong, refused) = (Mutex::new(vec![]), Mutex::new(vec![]));
    on_every_core(&programs, |(name, text)| {
        let dir = keep.as_deref().unwrap_or(dir.path());
        std::fs::create_dir_all(dir).unwrap();
        let file = format!("{name}.velt");
        std::fs::write(dir.join(&file), text).unwrap();
        let whole = velt(dir, &["run", &file], None);
        if whole.1.contains("error: ") {
            refused.lock().unwrap().push(format!("{name}: {}", whole.1));
            return;
        }
        let (out, said, ok) = velt(dir, &["run", &file], Some(units.path()));
        let by_units = (out, without_units(&said), ok);
        if by_units != (whole.0.clone(), without_units(&whole.1), whole.2) {
            wrong.lock().unwrap().push(format!(
                "{name}:\n{text}whole:\n{}{}by units:\n{}{}",
                whole.0, whole.1, by_units.0, by_units.1
            ));
        }
    });
    let (wrong, refused) = (wrong.into_inner().unwrap(), refused.into_inner().unwrap());
    println!(
        "units-shapes: {} programs, {} refused",
        programs.len(),
        refused.len()
    );
    assert!(
        wrong.is_empty(),
        "{} programs:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}
