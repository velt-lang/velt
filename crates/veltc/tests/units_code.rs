//! A program built by units runs the code a whole-program build of it runs: no call is direct where
//! the whole build goes through a table, no promise about a parameter is made that the whole build
//! doesn't make (`units_code/compare.rs`), and it prints the same (#7066). std's unit is checked
//! before the program exists, so an answer about the whole program that it settles alone shows here,
//! also where no output does: `Set.union` promised not to change a set of the program's own whose
//! `has` counts its calls, and printed the right set.
//!
//! The programs of `units_code/programs` have methods, traps and callbacks that change what std was
//! given. With them go a few goldens; `VELT_UNITS_CODE=all` takes every golden of `lang` and `std`
//! that overrides, implements or wraps something, the servers and the examples, and `VELT_UNITS_CODE=<text>` those whose path has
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

/// Goldens for every run, and an example: a proxy, overrides of std's classes, iterables, a cast, frozen values.
const GOLDENS: [&str; 15] = [
    // A std body checked again for the program, which names constants of modules it links for that alone.
    "lang/any_constructor_one_object",
    // The class of a value: only compared, kept by a std map, and read in another module.
    "lang/class_only_compared",
    "lang/class_kept_map_key",
    "lang/class_kept_modules",
    "lang/error_cause",
    "lang/instanceof_class_chains",
    "lang/operators_index",
    "lang/protected_members",
    "lang/proxy_callable",
    "lang/proxy_text",
    "lang/part_replaced_to_json_inner",
    "lang/union_classes",
    "std/set_map_return_this",
    // A server, whose state is what tasks share.
    "../../examples/http_hello",
    "std/json_own_tojson_throws_to_caller",
];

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

/// Makes std's unit in `units` as `file` needs it, which no build of a user's does.
fn make_unit(file: &Path, units: &Path) {
    let made = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(file.file_name().unwrap())
        .current_dir(file.parent().unwrap())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", units)
        .env("VELT_UNITS_MAKE", "1")
        .output();
    made.unwrap();
}

fn velt(dir: &Path, args: &[&str], units: Option<&Path>) -> (String, String, bool) {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_DEBUG_ALLOC", "1")
        .env_remove("VELT_UNITS_PACKAGES");
    match units {
        // As a build of a user's goes by units, but whatever the program's size.
        Some(kept) => cmd
            .env("VELT_UNITS", "always")
            .env("VELT_UNITS_DISK", kept)
            .env("VELT_UNITS_SAY", "1"),
        None => cmd.env("VELT_UNITS", "off"),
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
    /// It doesn't build: nothing to compare.
    No,
    /// It was built whole though units were asked for, and why.
    Whole(String),
}

fn compare(file: &Path, units: &Path) -> Compared {
    let (dir, name) = (file.parent().unwrap(), file.file_name().unwrap());
    let args = ["build", "--emit", "vir", name.to_str().unwrap()];
    let (whole, _, built) = velt(dir, &args, None);
    let (mut by_units, mut said, mut too) = velt(dir, &args, Some(units));
    if !said.contains("std's unit loaded from disk") {
        // The first program that needs a unit of its own.
        make_unit(file, units);
        (by_units, said, too) = velt(dir, &args, Some(units));
    }
    if built != too {
        let which = ["by units", "whole"][usize::from(built)];
        return Compared::Code(vec![format!("it builds only {which}:\n{said}")], 0);
    }
    if !built {
        return Compared::No;
    }
    let refused = |l: &&str| l.contains("built whole-program") || l.contains("can't serve");
    if let Some(why) = said.lines().find(refused) {
        return Compared::Whole(why.to_string());
    }
    if !said.contains("std's unit loaded from disk") {
        return Compared::Whole("it doesn't say that it loaded std's unit".to_string());
    }
    let (whole, by_units) = (Vir::of(&whole), Vir::of(&by_units));
    assert!(
        whole.fns.len() > 100,
        "{}: no code to compare",
        file.display()
    );
    Compared::Code(by_units.faults(&whole), by_units.more_open(&whole))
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
    make_unit(&units.path().join("warm.velt"), units.path());
    units
}

/// Constants that differ and are right: the golden, what the fault says, and why both builds are. A
/// fault that is none of these, in these programs too, is one.
const KNOWN: [(&str, &[&str], &str); 3] = [
    (
        "lang/extended_layouts.velt",
        &["velt.heap.alloc `128_u64` as argument 1, the whole build `8_u64`"],
        "std has the shape { x, y } too, so its objects carry their key order: 64 bytes, not 56, and a \
         buffer of 64-byte elements is aligned to 128",
    ),
    (
        "lang/overloads_interface_methods.velt",
        &[
            "arrayViewGet `3_u64` as argument 1, the whole build `2_u64`",
            "arrayViewPut `3_u64` as argument 1, the whole build `2_u64`",
            "arrayViewRemove `3_u64` as argument 1, the whole build `2_u64`",
        ],
        "the number of a view's type, one more by units, the same where a view is found, kept and removed",
    ),
    (
        "lang/proxy_trap_throws_async.velt",
        &["schedBox `40_u64` as argument 3, the whole build `32_u64`"],
        "what a proxy's trap throws is an `any` by units and an `Error` whole, so the promise's result is 8 \
         bytes more: not only layout, the unit catches what the whole build doesn't (#7412)",
    ),
];

/// Is `fault`, of the program at `file`, one of [`KNOWN`]?
fn known(file: &Path, fault: &str) -> bool {
    let path = file.to_string_lossy().replace('\\', "/");
    (KNOWN.iter()).any(|(golden, says, _)| {
        path.ends_with(&format!("/golden/{golden}")) && says.iter().any(|s| fault.ends_with(s))
    })
}

/// Compares `files` on every core; the faults of all, and how many had code to compare.
fn compare_all(files: &[PathBuf]) -> (Vec<String>, usize) {
    let units = with_unit();
    let (open, compared) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (faults, whole) = (Mutex::new(vec![]), Mutex::new(vec![]));
    on_every_core(files, |file| {
        let (found, more) = match compare(file, units.path()) {
            Compared::Code(found, more) => (found, more),
            Compared::No => return,
            Compared::Whole(why) => {
                whole.lock().unwrap().push(why);
                return;
            }
        };
        compared.fetch_add(1, Ordering::Relaxed);
        open.fetch_add(more, Ordering::Relaxed);
        let found = found
            .into_iter()
            .filter(|f| !known(file, f))
            .map(|f| format!("{}: {f}", file.display()));
        faults.lock().unwrap().extend(found);
    });
    let compared = compared.into_inner();
    // Right, and slower: a jump of it is worth a look.
    let open = open.into_inner();
    println!("units-code: {compared} programs, {open} calls more through a value by units");
    // Compared with themselves they would tell nothing: few may be.
    let whole = whole.into_inner().unwrap();
    println!("units-code: {} built whole: {whole:#?}", whole.len());
    assert!(
        whole.len() * 20 <= compared,
        "{} programs were built whole and {compared} by units",
        whole.len()
    );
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
    for dir in ["lang", "std", "std/http_server", "../../examples"] {
        for e in std::fs::read_dir(goldens.join(dir)).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_none_or(|e| e != "velt") {
                continue;
            }
            let of_kind = || {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                !matches!(dir, "lang" | "std") || KINDS.iter().any(|k| text.contains(k))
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
    let units = with_unit();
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
