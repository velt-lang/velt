//! The unit of std with a program's packages, with nothing set (velt_sema `units::at`, veltc
//! `driver::units_background`, #7066): a program that depends on fetched packages, whoever wrote them, has the unit
//! made by its builds and starts from it. The other tests of such units say so
//! (`VELT_UNITS_PACKAGES=all`), which the maker's process would get too.

mod no_window;
mod test_dir;
mod unit_makers;
mod unit_turn;
mod velt_cli;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const STARTED: &str = "making the unit in the background";
/// Why nothing is made then.
const EDITED: &str = "one of them can be edited, and no check before this one lacked the same";
const LACKS: &str = "no unit on disk with the program's packages";
/// The same where one on disk has a part of them, which a maker's other work may have left: the fetched ones.
const PART: &str = "modules of the program's packages: the others are checked with it";

/// Does a command that said this lack the unit with all of its packages?
fn lacks(said: &str) -> bool {
    said.contains(LACKS) || said.contains(PART)
}

/// A program with async code, whose debug build starts from std's unit.
const PROGRAM: &str = r#"import { route } from "acme/routes";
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

/// A repository with the package `name`: its address.
fn repository(dir: &Path, name: &str, code: &str) -> String {
    manifest(dir, name, "");
    put(&dir.join("src/lib.velt"), code);
    git(dir, &["init", "-q", "-b", "main"]);
    commit(dir);
    let path = dir.display().to_string().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{path}")
}

fn commit(dir: &Path) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "all"]);
}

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

/// What a build of `app` says, once there is the memory for a maker: other tests' may have it.
fn build(app: &Path, home: &Path) -> String {
    let (ended_well, said) = try_build(app, home);
    assert!(ended_well, "{said}");
    said
}

/// The same of one that may fail, and whether it did not.
fn try_build(app: &Path, home: &Path) -> (bool, String) {
    try_to(&["build", "src/main.velt", "-o", "app.out"], &[], app, home)
}

/// The same of any command, with what it prints, and `env` set.
fn try_to(args: &[&str], env: &[(&str, &str)], app: &Path, home: &Path) -> (bool, String) {
    put(&home.join("gitconfig"), "");
    let start = Instant::now();
    loop {
        let o = unit_makers::at_work_under_load(&mut velt_cli::command())
            .args(args)
            .current_dir(app)
            .env("VELT_HOME", home)
            .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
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
            .envs(env.iter().copied())
            .output()
            .unwrap();
        let said = [&o.stderr[..], &o.stdout].concat();
        let said = String::from_utf8_lossy(&said).into_owned();
        let lacks = said.contains("not made in the background") && said.contains("of memory");
        let never = said.contains("the machine has");
        if !lacks || never || start.elapsed() > Duration::from_secs(240) {
            return (o.status.success(), said);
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
    std::fs::read_to_string(mark).is_ok_and(|t| t.starts_with("never"))
}

const ROUTES: &str = "export function route(path: string): string {\n  return `to ${path}`;\n}\n";
const OTHER: &str = "export function twice(n: number): number {\n  return n * 2;\n}\n";

/// The project `app` with `dependencies`, its lock forgotten.
fn depend(app: &Path, dependencies: &str) {
    manifest(app, "app", &format!(", dependencies: {{ {dependencies} }}"));
    let _ = std::fs::remove_file(app.join("velt.lock.json"));
}

fn runs(app: &Path, prints: &str) {
    let exe = app.join("app.out");
    let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), prints);
}

/// Every mark there ever was in `units`: how many makers were started.
fn marks(units: &Path) -> usize {
    let all = std::fs::read_dir(units).into_iter().flatten().flatten();
    all.filter(|e| e.path().extension().is_some_and(|x| x == "mark"))
        .count()
}

/// With nothing set, the builds of a program make the unit with its packages, of two authors that velt knows
/// nothing of, and start from it. So they do with a package that can be edited here: the first of them, and once two lacked the same.
#[test]
fn packages_of_any_author_get_into_the_unit_with_nothing_set() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let routes = repository(&dir.join("routes"), "acme/routes", ROUTES);
    let theirs = repository(&dir.join("other"), "other", OTHER);
    let routes = format!("\"acme/routes\": {{ git: \"{routes}\", branch: \"main\" }}");
    let other = format!("other: {{ git: \"{theirs}\", branch: \"main\" }}");
    let (app, home) = (dir.join("app"), dir.join("home"));
    depend(&app, &format!("{routes}, {other}"));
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
    let third = build(&app, &home);
    assert!(third.contains("std's unit loaded from disk"), "{third}");
    assert!(
        !third.contains(LACKS) && !third.contains(STARTED),
        "{third}"
    );
    runs(&app, "[\"to /a\",4]");
    // One of them by its path: the first build that lacks it has it made, and while it is edited nothing is.
    let local = dir.join("routes").display().to_string().replace('\\', "/");
    depend(
        &app,
        &format!("\"acme/routes\": {{ path: \"{local}\" }}, {other}"),
    );
    let lib = dir.join("routes/src/lib.velt");
    // It holds what the fetched one did.
    let same = build(&app, &home);
    assert!(!same.contains(LACKS) && !same.contains(STARTED), "{same}");
    // The maker of the unit before goes on with what else there is to make of the packages, and has the units' lock
    // for a part of that. A maker started then ends at once and says nothing, which is meant: the next check that
    // lacks the unit starts it again. So the test waits until that work gave its lock back, and each maker it
    // counts on makes its unit. That work may leave a unit with the fetched package alone: a build then says that
    // one has a part, and there is one unit more.
    unit_makers::ended(&home.join("build-cache"));
    let before = made(&units, true).len();
    put(&lib, &ROUTES.replace("to ", "as "));
    let first = build(&app, &home);
    assert!(lacks(&first) && first.contains(STARTED), "{first}");
    assert_eq!(made(&units, true).len(), before + 1, "the unit with it");
    for to in ["at ", "on ", "in "] {
        put(&lib, &ROUTES.replace("to ", to));
        let edited = build(&app, &home);
        assert!(
            lacks(&edited) && edited.contains(EDITED) && !edited.contains(STARTED),
            "{edited}"
        );
        runs(&app, &format!("[\"{to}/a\",4]"));
    }
    unit_makers::ended(&home.join("build-cache"));
    let before = made(&units, true).len();
    let again = build(&app, &home);
    assert!(lacks(&again) && again.contains(STARTED), "{again}");
    assert_eq!(made(&units, true).len(), before + 1, "with the edited one");
    let served = build(&app, &home);
    assert!(!lacks(&served) && !served.contains(STARTED), "{served}");
    runs(&app, "[\"in /a\",4]");
    unit_makers::ended(&home.join("build-cache"));
    let kept = made(&units, true).len();
    // Half an edit, twice, leaves nothing against it, and with the edit taken back the unit is there.
    put(
        &lib,
        "export function route(path: string): string {\n  return `in",
    );
    for _ in 0..2 {
        let (ended_well, said) = try_build(&app, &home);
        assert!(!ended_well && !said.contains(STARTED), "{said}");
    }
    put(
        &lib,
        "export function route(path: string): string {\n  return path.lengt;\n}\n",
    );
    for _ in 0..2 {
        let (ended_well, said) = try_build(&app, &home);
        assert!(!ended_well && !said.contains(STARTED), "{said}");
    }
    assert_eq!((marks(&units), made(&units, true).len()), (0, kept));
    put(&lib, &ROUTES.replace("to ", "in "));
    let back = build(&app, &home);
    assert!(
        !lacks(&back) && !back.contains("left out of the unit"),
        "{back}"
    );
    runs(&app, "[\"in /a\",4]");
    unit_makers::ended(&home.join("build-cache"));
}

/// A package whose code no unit can have starts no maker, by any number of builds: the program's own check
/// says so. Another version of it that can be in one has it made.
#[test]
fn a_package_that_fits_in_no_unit_is_never_tried() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let routes = dir.join("routes");
    // It gives a function with a parameter to a type without one.
    let hides = "function shown(name: string): void {\n  console.log(typeof name);\n}\n\nexport function route(path: string): string {\n  const all: (() => void)[] = [];\n  if (path == \"\") {\n    const one: (name?: string) => void = (name?: string) => shown(name ?? \"\");\n    all.push(one);\n  }\n  return `to ${path} ${all.length}`;\n}\n";
    let git_routes = repository(&routes, "acme/routes", hides);
    let theirs = repository(&dir.join("other"), "other", OTHER);
    let needs = format!("\"acme/routes\": {{ git: \"{git_routes}\", branch: \"main\" }}, other: {{ git: \"{theirs}\", branch: \"main\" }}");
    let (app, home) = (dir.join("app"), dir.join("home"));
    depend(&app, &needs);
    put(&app.join("src/main.velt"), PROGRAM);
    let units =
        velt_build_cache::Cache::new(&home.join("build-cache"), u64::MAX).own_dir("std-unit");
    let first = build(&app, &home);
    if first.contains("the machine has") {
        eprintln!("skipped: {first}");
        return;
    }
    assert_eq!(made(&units, false).len(), 1, "std's unit: {first}");
    for _ in 0..3 {
        let said = build(&app, &home);
        let why = "no unit is made with the program's packages: one of them converts a function to a type with other parameters";
        assert!(said.contains(LACKS) && said.contains(why), "{said}");
        assert!(!said.contains(STARTED), "{said}");
        assert_eq!((marks(&units), made(&units, true).len()), (0, 0));
    }
    runs(&app, "[\"to /a 0\",4]");
    // The lock has another commit.
    put(&routes.join("src/lib.velt"), ROUTES);
    commit(&routes);
    depend(&app, &needs);
    let said = build(&app, &home);
    assert!(said.contains(STARTED), "{said}");
    assert_eq!(made(&units, true).len(), 1, "of the other version");
    unit_makers::ended(&home.join("build-cache"));
}

/// What a build says that goes whole for the size of the program.
const LARGE: &str = "checked whole, which costs less: it has";

fn large(code: &str) -> String {
    format!("{code}{}", "// so that it has much source\n".repeat(3_000))
}

/// What a check found of a large package isn't taken for another version of it: one that fits in no unit counts
/// for the size of the program, and the next one, which nothing is known of yet, doesn't.
#[test]
fn what_is_known_of_a_large_package_is_of_its_version() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let routes = dir.join("routes");
    let hides = "export function route(path: string): string {\n  const one: (name?: string) => void = (name?: string) => console.log(name ?? \"\");\n  const all: (() => void)[] = [one];\n  return `to ${path} ${all.length}`;\n}\n";
    let git_routes = repository(&routes, "acme/routes", &large(hides));
    let theirs = repository(&dir.join("other"), "other", OTHER);
    let needs = format!("\"acme/routes\": {{ git: \"{git_routes}\", branch: \"main\" }}, other: {{ git: \"{theirs}\", branch: \"main\" }}");
    let (app, home) = (dir.join("app"), dir.join("home"));
    depend(&app, &needs);
    put(&app.join("src/main.velt"), PROGRAM);
    let units =
        velt_build_cache::Cache::new(&home.join("build-cache"), u64::MAX).own_dir("std-unit");
    let first = build(&app, &home);
    if first.contains("the machine has") {
        eprintln!("skipped: {first}");
        return;
    }
    assert_eq!(made(&units, false).len(), 1, "std's unit: {first}");
    // Before any build that started from it: one that went whole since would say that a large program may.
    put(&routes.join("src/lib.velt"), &large(ROUTES));
    commit(&routes);
    depend(&app, &needs);
    let next = build(&app, &home);
    assert!(
        !next.contains(LARGE) && next.contains("std's unit costs less"),
        "{next}"
    );
    made(&units, true);
    unit_makers::ended(&home.join("build-cache"));
}

/// The app of `dir` with `lib` by its path and the fetched `other`; its home, and where its units go.
fn by_path(dir: &Path, native: &str, lib: &str, main: &str) -> (PathBuf, PathBuf, PathBuf) {
    let theirs = repository(&dir.join("other"), "other", OTHER);
    manifest(&dir.join("lib"), "lib", native);
    put(&dir.join("lib/src/lib.velt"), lib);
    let (app, home) = (dir.join("app"), dir.join("home"));
    manifest(
        &app,
        "app",
        &format!(", allowNative: [\"lib\"], dependencies: {{ lib: {{ path: \"../lib\" }}, other: {{ git: \"{theirs}\", branch: \"main\" }} }}"),
    );
    put(&app.join("src/main.velt"), main);
    let units =
        velt_build_cache::Cache::new(&home.join("build-cache"), u64::MAX).own_dir("std-unit");
    (app, home, units)
}

/// Builds `app` until one starts from a unit with its packages: what each said. `None` on a machine without the
/// memory for a maker.
fn until_by_unit(app: &Path, home: &Path, units: &Path) -> Option<Vec<(bool, String)>> {
    until_served(
        &["build", "src/main.velt", "-o", "app.out"],
        app,
        home,
        units,
    )
}

/// The same of any command.
fn until_served(
    args: &[&str],
    app: &Path,
    home: &Path,
    units: &Path,
) -> Option<Vec<(bool, String)>> {
    let mut all = vec![];
    for _ in 0..8 {
        all.push(try_to(args, &[], app, home));
        let (_, said) = all.last().unwrap();
        if said.contains("the machine has") {
            eprintln!("skipped: {said}");
            return None;
        }
        if said.contains("std's unit loaded from disk") && !said.contains(LACKS) {
            return Some(all);
        }
        made(units, true);
    }
    panic!("no unit serves it: {all:?}");
}

/// `velt check` of `app` by the unit with its packages ends and prints as one by no unit.
fn checks_the_same(app: &Path, home: &Path, ends_well: bool, says: &[&str]) {
    let check = |env| try_to(&["check", "src/main.velt"], env, app, home);
    let (by_unit, whole) = (check(&[]), check(&[("VELT_UNITS", "off")]));
    let said = &by_unit.1;
    assert!(
        said.contains("std's unit loaded from disk") && !said.contains(LACKS),
        "{said}"
    );
    let lines = |said: &str| -> Vec<String> {
        let of_units = |l: &&str| !l.starts_with("velt-units: ");
        said.lines().filter(of_units).map(str::to_string).collect()
    };
    assert_eq!((by_unit.0, lines(said)), (whole.0, lines(&whole.1)));
    assert_eq!(by_unit.0, ends_well, "{said}");
    for what in says {
        assert!(said.contains(what), "{what}: {said}");
    }
}

/// What is said of a package in the unit is what is said of it when it is checked with the program: its warnings,
/// and what of its C declarations its headers don't have.
#[test]
fn a_package_by_its_path_says_the_same_from_the_unit() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let warns = "export function none(v: JsonValue | undefined): boolean {\n  return v?.isNull() === true;\n}\n";
    let main = "import { none } from \"lib\";\nimport { twice } from \"other\";\n\nasync function main() {\n  await sleep(1);\n  console.log(JSON.stringify([none(undefined), twice(2)]));\n}\n";
    let (app, home, units) = by_path(&dir.join("warns"), "", warns, main);
    let Some(all) = until_by_unit(&app, &home, &units) else {
        return;
    };
    assert!(all.len() >= 2, "{all:?}");
    for (ended_well, said) in &all {
        let warned = said.matches("`v?.isNull()` is never true").count();
        assert!(*ended_well && warned == 1, "{said}");
    }
    checks_the_same(&app, &home, true, &["is never true"]);
    unit_makers::ended(&home.join("build-cache"));

    if std::env::var_os("VELT_ZIG").is_none_or(|z| z.is_empty()) {
        eprintln!("skipped: set VELT_ZIG to a zig 0.17.1 to check C declarations");
        return;
    }
    let native = ", native: { c: { c: { headers: [\"<string.h>\", \"<stdlib.h>\"] } } }";
    let wrong = "import { CString } from \"velt/ffi\";\n\ndeclare c(\"c\") function strlen(s: CString): u32;\ndeclare c const RAND_NOT_THERE: i32;\ndeclare c struct div_t { quot: i32; rem: i64; }\ndeclare c(\"c\") function div(a: i32, b: i32): div_t;\n\nexport function len(s: string): u32 {\n  // SAFETY: a CString is NUL-terminated.\n  return unsafe { strlen(new CString(s)) };\n}\n\nexport function most(): i32 {\n  return RAND_NOT_THERE;\n}\n\nexport function half(n: i32): i32 {\n  // SAFETY: 2 is not 0.\n  return unsafe { div(n, 2) }.quot;\n}\n";
    let main = "import { len } from \"lib\";\nimport { twice } from \"other\";\n\nasync function main() {\n  await sleep(1);\n  console.log(JSON.stringify([len(\"abc\"), twice(2)]));\n}\n";
    let (app, home, units) = by_path(&dir.join("wrong"), native, wrong, main);
    let Some(all) = until_by_unit(&app, &home, &units) else {
        return;
    };
    for (ended_well, said) in &all {
        let told = said.contains("error: C function `strlen` returns `__size_t` in string.h");
        assert!(!ended_well && told, "{said}");
    }
    let all_three = ["C function `strlen` returns", "RAND_NOT_THERE", "div_t"];
    checks_the_same(&app, &home, false, &all_three);
    // With the right declaration both are as they should be.
    put(
        &dir.join("wrong/lib/src/lib.velt"),
        &(wrong.replace("u32", "usize"))
            .replace("RAND_NOT_THERE", "RAND_MAX")
            .replace("rem: i64", "rem: i32"),
    );
    let all = until_by_unit(&app, &home, &units).unwrap();
    assert!(all.iter().all(|(ended_well, _)| *ended_well), "{all:?}");
    checks_the_same(&app, &home, true, &["headers checked"]);
    runs(&app, "[3,4]");
    unit_makers::ended(&home.join("build-cache"));
}

/// A package whose one declaration without code is a C function, in a program that a check by the unit leaves most
/// of std out of: the check compares the function with its header, as one by no unit does. (Its definition is in the
/// unit, so such a check once found nothing to make a program for, ended well and said "headers listed".)
#[test]
fn a_check_by_the_unit_compares_a_package_s_c_function_with_its_header() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    if std::env::var_os("VELT_ZIG").is_none_or(|z| z.is_empty()) {
        eprintln!("skipped: set VELT_ZIG to a zig 0.17.1 to check C declarations");
        return;
    }
    let native = ", native: { c: { c: { headers: [\"<string.h>\", \"<stdlib.h>\"] } } }";
    // A C struct of another module, which a function returns by value: the unit leaves its definition to the program.
    let c = "export declare c struct div_t {\n  quot: i32;\n  rem: i32;\n}\n\nexport declare c(\"c\") function div(a: i32, b: i32): div_t;\n";
    let wrong = "import { CString } from \"velt/ffi\";\nimport * as c from \"./c\";\n\ndeclare c(\"c\") function strlen(s: CString): u32;\n\nexport function len(s: string): u32 {\n  // SAFETY: a CString is NUL-terminated.\n  return unsafe { strlen(new CString(s)) };\n}\n\nfunction quot(d: c.div_t): i32 {\n  return d.quot;\n}\n\nexport function half(n: i32): i32 {\n  // SAFETY: 2 is not 0.\n  return quot(unsafe { c.div(n, 2) });\n}\n";
    // Not one that a second check goes through whole: that one reads every definition.
    let main = "import { len } from \"lib\";\nimport { twice } from \"other\";\n\nfunction main() {\n  console.log(len(\"abc\"), twice(2), JSON.stringify([1]), typeof fetch);\n}\n";
    let (app, home, units) = by_path(&dir.join("c"), native, wrong, main);
    put(&dir.join("c/lib/src/c.velt"), c);
    let check = ["check", "src/main.velt"];
    let told = "error: C function `strlen` returns `__size_t` in string.h";
    for (lib, ends_well, says) in [
        (wrong.to_string(), false, told),
        (wrong.replace("u32", "usize"), true, "headers checked"),
    ] {
        put(&dir.join("c/lib/src/lib.velt"), &lib);
        let Some(all) = until_served(&check, &app, &home, &units) else {
            return;
        };
        assert!(all.len() >= 2, "{all:?}");
        for (ended_well, said) in &all {
            assert!(*ended_well == ends_well && said.contains(says), "{said}");
        }
        let by_unit = &all.last().unwrap().1;
        assert!(
            by_unit.contains(" to its unit") && !by_unit.contains("left 0 to its unit"),
            "{by_unit}"
        );
        checks_the_same(&app, &home, ends_well, &[says]);
    }
    unit_makers::ended(&home.join("build-cache"));
}

/// Where a package that can be edited can't be in a unit with this program, which extends a class of it, or with any,
/// for what its code does, the fetched ones are in one without it.
#[test]
fn a_package_by_its_path_keeps_no_fetched_one_from_the_unit() {
    let _turn = unit_turn::turn();
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let shape = "export class Shape {\n  area(): number {\n    return 1;\n  }\n}\n\nexport function area(s: Shape): number {\n  return s.area();\n}\n";
    let extends = "import { area, Shape } from \"lib\";\nimport { twice } from \"other\";\n\nclass Square extends Shape {\n  override area(): number {\n    return 4;\n  }\n}\n\nasync function main() {\n  await sleep(1);\n  console.log(JSON.stringify([area(new Square()), twice(2)]));\n}\n";
    let converts = "export function area(n: number): number {\n  const one: (name?: string) => void = (name?: string) => console.log(name ?? \"\");\n  const all: (() => void)[] = [one];\n  return n + all.length;\n}\n";
    let calls = "import { area } from \"lib\";\nimport { twice } from \"other\";\n\nasync function main() {\n  await sleep(1);\n  console.log(JSON.stringify([area(3), twice(2)]));\n}\n";
    for (name, lib, main) in [("extends", shape, extends), ("converts", converts, calls)] {
        let (app, home, units) = by_path(&dir.join(name), "", lib, main);
        let mut said = String::new();
        let mut served = false;
        for _ in 0..9 {
            said = build(&app, &home);
            if said.contains("the machine has") {
                eprintln!("skipped: {said}");
                return;
            }
            made(&units, true);
            served = said.contains("packages that can be edited are left out of the unit")
                && !said.contains("the packages are left out of the unit")
                && said.contains("std's unit loaded from disk")
                && !said.contains(LACKS);
            if served {
                break;
            }
        }
        assert!(served, "{name}: {said}");
        runs(&app, "[4,4]");
        unit_makers::ended(&home.join("build-cache"));
    }
}

/// How a package is checked and built is nobody's name: no source of the compiler has that of one of this repository's
/// packages, but the lists of names that were changed, which only messages are made of.
#[test]
fn the_compiler_names_no_package() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut names: Vec<String> = vec!["velt/db/".into(), "http-server".into()];
    for package in std::fs::read_dir(root.join("packages")).unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(package.path().join("package.velt")) else {
            continue;
        };
        let name = text
            .split_once("name: \"")
            .and_then(|(_, t)| t.split_once('"'));
        // Those of one word are words of other things too.
        names.extend(name.map(|n| n.0.to_string()).filter(|n| n.contains('/')));
    }
    assert!(
        names.iter().any(|n| n == "velt/net/http/server"),
        "{names:?}"
    );
    const MESSAGES: &[&str] = &[
        "vpm/src/manifest/names.rs",
        "vpm/src/manifest/schema.rs",
        "vpm/src/other_release.rs",
        "velt_loader/src/pick.rs",
    ];
    let (mut found, mut read, mut open) = (vec![], 0, vec![root.join("crates")]);
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let shown = path.display().to_string().replace('\\', "/");
            let is_test =
                ["tests", "testdata", "target"].contains(&&*entry.file_name().to_string_lossy());
            if path.is_dir() && !is_test && !shown.contains("/xtask/") {
                open.push(path);
            } else if shown.ends_with(".rs") && !shown.ends_with("tests.rs") {
                if MESSAGES.iter().any(|m| shown.ends_with(m)) {
                    continue;
                }
                read += 1;
                let text = std::fs::read_to_string(&path).unwrap();
                // The unit tests below the code may name what they like.
                let code = text.split("#[cfg(test)]\nmod ").next().unwrap_or_default();
                let lines = code.lines().filter(|l| !l.trim_start().starts_with("//"));
                let named = |l: &&str| names.iter().any(|n| l.contains(&format!("\"{n}")));
                found.extend(
                    lines
                        .filter(named)
                        .map(|l| format!("{shown}: {}", l.trim())),
                );
            }
        }
    }
    assert!(read > 500, "only {read} files");
    assert!(found.is_empty(), "{}", found.join("\n"));
}
