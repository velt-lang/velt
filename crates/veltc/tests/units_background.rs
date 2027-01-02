//! std's unit, made in the background by the first debug build that lacks it (veltc
//! `driver::units_background`, #7066): one maker, whatever happens to it, and nothing any later
//! command waits for.

mod no_window;
mod test_dir;
mod unit_makers;
mod unit_turn;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

const STARTED: &str = "making the unit in the background";

/// A program with async code, whose debug build starts from std's unit.
const PROGRAM: &str =
    "async function main() {\n  await sleep(1);\n  console.log(JSON.stringify(3));\n}\n";

/// This velt in `dir`, with nothing said of units but that it tells what it does, and a build cache
/// of the test's own, in which one starts only when asked.
fn velt(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    unit_makers::at_work_under_load(&mut cmd)
        .args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_CACHE_WARM", "on")
        .env("VELT_UNITS_SAY", "1")
        // A build repeated for want of memory ([`output`]) builds all of the program again.
        .env("VELT_BUILD_STAMP", "off")
        // CI starts none of its own.
        .env_remove("CI")
        .env_remove("VELT_UNITS")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_MAKE");
    cmd
}

fn said(out: std::process::Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Did the command that said this start no maker for want of memory?
fn lacks_memory(said: &str) -> bool {
    said.contains("not made in the background") && said.contains("of memory")
}

/// What `cmd` gives once there is the memory for a maker: the other tests' makers may have it all
/// for a while.
fn output(cmd: &mut Command) -> std::process::Output {
    let start = Instant::now();
    loop {
        let out = cmd.output().unwrap();
        let lacks = lacks_memory(&String::from_utf8_lossy(&out.stderr));
        if !lacks || start.elapsed() > Duration::from_secs(240) {
            return out;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// A build of the program with an output of its own.
fn build_command(dir: &Path, output: &str) -> Command {
    velt(dir, &["build", "main.velt", "-o", output])
}

/// What such a build says.
fn build(dir: &Path, name: &str) -> String {
    said(output(&mut build_command(dir, name)))
}

/// A build that starts a maker.
fn starts(dir: &Path, output: &str) {
    let said = build(dir, output);
    assert!(said.contains(STARTED), "{output}: {said}");
}

/// Where a test's units go, and its turn ([`unit_turn::turn`]).
struct Units(PathBuf, #[allow(dead_code)] std::fs::File);

impl std::ops::Deref for Units {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

/// The test's directory with the program, and where its units go; `None` on a machine without the
/// memory for a maker, which starts none.
fn program(dir: &Path) -> Option<Units> {
    let turn = unit_turn::turn();
    std::fs::write(dir.join("main.velt"), PROGRAM).unwrap();
    let units = velt_build_cache::Cache::new(&dir.join("cache"), u64::MAX).own_dir("std-unit");
    std::fs::create_dir_all(&units).unwrap();
    // The lock keeps this one's maker from making anything.
    let lock = std::fs::File::create(units.join("making.lock")).unwrap();
    lock.lock().unwrap();
    // The other tests' makers may have the memory, or the machine has too little of it for any.
    let mut first = said(build_command(dir, "first").output().unwrap());
    if lacks_memory(&first) && !first.contains("the machine has") {
        first = build(dir, "first");
    }
    if lacks_memory(&first) {
        // Nobody sees what a test that passes says: in CI one passes unrun only on a machine that
        // never has the memory.
        let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty());
        assert!(
            !ci || first.contains("the machine has"),
            "not run for want of memory: {first}"
        );
        eprintln!("skipped: {first}");
        return None;
    }
    assert!(first.contains(STARTED), "{first}");
    until(&units, "a maker beside another stays", || {
        files(&units, "mark").is_empty()
    });
    assert!(files(&units, "unit").is_empty());
    Some(Units(units, turn))
}

fn files(units: &Path, extension: &str) -> Vec<PathBuf> {
    (std::fs::read_dir(units).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == extension))
        .collect()
}

fn until(units: &Path, what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(240),
            "{what}: {}",
            unit_makers::state(units)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Is a maker at work, on the unit or on what it makes of the packages after? The system takes its locks back
/// however it ends.
fn working(units: &Path) -> bool {
    let held = |lock: PathBuf| std::fs::File::create(lock).is_ok_and(|f| f.try_lock().is_err());
    // `<cache>/v<n>/std-unit/own`.
    let cache = units.ancestors().nth(3).unwrap();
    held(units.join("making.lock")) || held(cache.join("warm/packages.lock"))
}

/// Waits for the unit, and for its maker to end.
fn made(units: &Path) -> PathBuf {
    until(units, "no unit was made", || {
        !files(units, "unit").is_empty()
    });
    until(units, "the maker goes on", || {
        files(units, "mark").is_empty() && !working(units)
    });
    files(units, "unit").remove(0)
}

#[test]
fn of_ten_builds_one_starts_a_maker_and_the_next_build_takes_its_unit() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let builds: Vec<String> = std::thread::scope(|s| {
        let build = |i: usize| build(dir, &format!("out{i}"));
        let all: Vec<_> = (0..10).map(|i| s.spawn(move || build(i))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let started = builds.iter().filter(|b| b.contains(STARTED)).count();
    assert_eq!(started, 1, "{builds:#?}");
    made(&units);
    let next = build(dir, "next");
    assert!(next.contains("std's unit loaded from disk"), "{next}");
    assert!(!next.contains(STARTED), "{next}");
    // It leaves its unit and the unit's facts, and nothing it worked with.
    assert_eq!(files(&units, "facts").len(), 1);
    assert!(files(&units, "tmp").is_empty());
    let left = |e: std::fs::DirEntry| e.file_name().to_string_lossy().starts_with("warm-");
    assert!(!(std::fs::read_dir(&*units).unwrap()).any(|e| left(e.unwrap())));
}

/// Who reads a build's output to its end has it when the build is done, not when the maker it
/// started is: that one holds none of its pipes. Nor is it in the user's directory.
#[test]
fn a_build_s_output_ends_while_its_maker_works() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let own = dir.join("own");
    std::fs::create_dir(&own).unwrap();
    std::fs::write(own.join("main.velt"), PROGRAM).unwrap();
    let mut cmd = velt(dir, &["build", "main.velt"]);
    // Relative places are the build's, not the maker's.
    cmd.current_dir(&own).env("VELT_BUILD_CACHE", "../cache");
    // `output` reads both to their ends.
    let err = said(output(&mut cmd));
    assert!(err.contains(STARTED), "{err}");
    // It takes seconds: it is at work, or about to be, when the output has ended.
    assert!(
        files(&units, "unit").is_empty(),
        "the output ended with the maker"
    );
    std::fs::remove_dir_all(&own).unwrap();
    made(&units);
}

/// The unit made is the one every program starts from, also one that asks something of std's own code.
/// Lost beside its facts it is made again; and where that fails, another unit there, however new, is
/// not taken for it.
#[test]
fn a_unit_lost_beside_its_facts_is_made_again() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "first");
    let unit = made(&units);
    let end = PROGRAM.trim_end().strip_suffix('}').unwrap();
    let asks = "  const o: any = Object.create(null);\n  console.log(\"a\" in o);\n";
    std::fs::write(dir.join("main.velt"), format!("{end}{asks}}}\n")).unwrap();
    let ran = output(&mut velt(dir, &["run", "main.velt"]));
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "3\nfalse\n");
    let next = said(ran);
    assert!(next.contains("std's unit loaded from disk"), "{next}");
    assert!(
        !next.contains("can't serve") && !next.contains(STARTED),
        "{next}"
    );
    let bytes = std::fs::read(&unit).unwrap();
    std::fs::remove_file(&unit).unwrap();
    // Of two commands that find it so at once, one has it made.
    let gate = std::sync::Barrier::new(2);
    let lost = std::thread::scope(|s| {
        let lost = |name| {
            gate.wait();
            build(dir, name)
        };
        let two = [
            s.spawn(move || lost("lost")),
            s.spawn(move || lost("lost too")),
        ];
        two.map(|t| t.join().unwrap())
    });
    let started = lost.iter().filter(|b| b.contains(STARTED)).count();
    assert_eq!(started, 1, "{lost:#?}");
    assert_eq!(made(&units), unit);
    assert!(std::fs::read(&unit).unwrap() == bytes, "another unit");
    std::fs::remove_file(&unit).unwrap();
    std::fs::create_dir(&unit).unwrap();
    std::fs::write(unit.join("in the way"), "").unwrap();
    std::fs::write(units.join("0123456789abcdef.unit"), "another std's").unwrap();
    starts(dir, "refused");
    let mark = || files(&units, "mark").into_iter().next();
    until(&units, "no answer of the maker", || {
        mark().is_none_or(|m| std::fs::read_to_string(m).is_ok_and(|t| t.starts_with("refused")))
    });
    assert!(mark().is_some(), "taken for made");
    until(&units, "the maker goes on", || !working(&units));
}

/// The program's own time doesn't count: the maker is started before it.
#[test]
fn a_run_starts_a_maker_and_runs_its_program() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let out = output(&mut velt(dir, &["run", "main.velt"]));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n");
    let ran = said(out);
    assert!(ran.contains(STARTED), "{ran}");
    made(&units);
}

#[test]
fn a_maker_that_is_killed_leaves_nothing_a_later_command_waits_for() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let mark = units.join("killed.mark");
    let mut maker = velt(dir, &["cache", "make-std-unit", "--mark"]);
    maker
        .arg(&mark)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", &*units)
        .env("VELT_UNITS_MAKE", "1");
    let mut maker = maker.spawn().unwrap();
    until(&units, "the maker takes no lock", || working(&units));
    maker.kill().unwrap();
    maker.wait().unwrap();
    assert!(!working(&units), "its lock is held");
    assert!(files(&units, "unit").is_empty());
    // The next build starts one, though a mark says that a maker was started, as old as one gets.
    let first = build(dir, "one");
    assert!(first.contains(STARTED), "{first}");
    made(&units);
}

/// The disk is full, as far as the unit goes: it can't be put in its place.
#[test]
fn a_unit_that_cannot_be_written_is_tried_once_a_day() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "one");
    let unit = made(&units);
    std::fs::remove_file(&unit).unwrap();
    std::fs::remove_file(files(&units, "facts").remove(0)).unwrap();
    std::fs::create_dir(&unit).unwrap();
    std::fs::write(unit.join("in the way"), "").unwrap();
    starts(dir, "two");
    let mark = || files(&units, "mark").into_iter().next();
    until(&units, "no answer of the maker", || {
        (mark().and_then(|m| std::fs::read_to_string(m).ok()))
            .is_some_and(|t| t.starts_with("refused"))
    });
    until(&units, "the maker goes on", || !working(&units));
    assert!(
        files(&units, "tmp").is_empty(),
        "a part of the unit is left"
    );
    assert!(files(&units, "facts").is_empty(), "facts of no unit");
    for output in ["three", "four"] {
        let next = build(dir, output);
        assert!(next.contains("tried within the last day"), "{next}");
    }
    // A day later it is tried again.
    let file = std::fs::File::options().write(true).open(mark().unwrap());
    let day = Duration::from_secs(25 * 60 * 60);
    file.unwrap().set_modified(SystemTime::now() - day).unwrap();
    std::fs::remove_dir_all(&unit).unwrap();
    starts(dir, "five");
    made(&units);
}

/// A check of a program that loads much of std starts from the unit too, and has it made.
#[test]
fn a_check_that_lacks_the_unit_has_it_made() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    std::fs::write(dir.join("much.velt"), "console.log(typeof fetch);\n").unwrap();
    let check = || said(output(&mut velt(dir, &["check", "much.velt"])));
    let first = check();
    assert!(first.contains(STARTED), "{first}");
    let unit = made(&units);
    let next = check();
    assert!(next.contains("std's unit loaded from disk"), "{next}");
    assert!(!next.contains(STARTED), "{next}");
    std::fs::remove_file(unit).unwrap();
    let lost = check();
    assert!(lost.contains(STARTED), "{lost}");
    made(&units);
    // Nor does it say or end otherwise than without, with errors in the program and without.
    for text in ["", "const n: number = \"no\";\n"] {
        let program = format!("{text}console.log(typeof fetch);\n");
        std::fs::write(dir.join("much.velt"), program).unwrap();
        let ends = |warm: &str| {
            for old in ["unit", "facts"].map(|x| files(&units, x)).concat() {
                std::fs::remove_file(old).unwrap();
            }
            let mut cmd = velt(dir, &["check", "much.velt"]);
            let cmd = cmd
                .env_remove("VELT_UNITS_SAY")
                .env("VELT_CACHE_WARM", warm);
            cmd.output().unwrap()
        };
        let without = ends("off");
        assert!(files(&units, "mark").is_empty());
        assert_eq!(without.status.success(), text.is_empty());
        assert_eq!(ends("on"), without, "{text}");
        made(&units);
    }
}

/// A program the unit saves nothing has none made, and says why when asked; `VELT_UNITS=always` asks
/// nothing of what it costs, and has the unit made that its next build starts from.
#[test]
fn a_small_program_has_none_made_but_when_always_asked() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let small = "const a = [1, 2];\nconsole.log(`${a.length}`);\n";
    std::fs::write(dir.join("main.velt"), small).unwrap();
    let not = build(dir, "small");
    assert!(!not.contains(STARTED), "{not}");
    let why = "none is made for this program: it has no async code, regular expression or JSON";
    assert!(not.contains(why), "{not}");
    assert!(files(&units, "mark").is_empty());
    let always = |name: &str| {
        let mut cmd = build_command(dir, name);
        said(output(cmd.env("VELT_UNITS", "always")))
    };
    let first = always("always");
    assert!(first.contains(STARTED), "{first}");
    made(&units);
    let next = always("next");
    assert!(next.contains("std's unit loaded from disk"), "{next}");
    assert!(!next.contains(STARTED), "{next}");
}

/// A small program whose first build would go by the unit for what its text has (a `Map`) has one made where
/// there is none, as its next builds start from it.
#[test]
fn a_small_program_with_a_map_has_the_unit_made() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let map = "const m = new Map<string, number>();\nm.set(\"a\", 1);\nconsole.log(m.size);\n";
    std::fs::write(dir.join("main.velt"), map).unwrap();
    let first = build(dir, "first");
    assert!(first.contains(STARTED), "{first}");
    made(&units);
    let next = build(dir, "next");
    assert!(next.contains("std's unit loaded from disk"), "{next}");
}

#[test]
fn nothing_is_started_where_the_user_says_so_or_a_unit_does_not_serve() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    std::fs::write(dir.join("plain.velt"), "console.log(1);\n").unwrap();
    let cases: &[(&[&str], &str, &str)] = &[
        (&["build", "main.velt"], "CI", "true"),
        (&["build", "main.velt"], "VELT_CACHE_WARM", "off"),
        // A cache made for a test, or for one build.
        (&["build", "main.velt"], "VELT_CACHE_WARM", ""),
        (&["build", "main.velt"], "VELT_UNITS", "off"),
        // Builds and checks that take no unit.
        (&["build", "plain.velt"], "VELT_UNITS", ""),
        (&["check", "main.velt"], "VELT_UNITS", ""),
    ];
    for (args, name, value) in cases {
        let mut cmd = velt(dir, args);
        cmd.env(name, value);
        let out = said(cmd.output().unwrap());
        assert!(!out.contains(STARTED), "{args:?} {name}={value}: {out}");
        assert!(files(&units, "mark").is_empty(), "{args:?} {name}={value}");
    }
    // Nor is anything said of it to who doesn't ask.
    let mut quiet = velt(dir, &["build", "main.velt"]);
    quiet
        .env_remove("VELT_UNITS_SAY")
        .env("VELT_CACHE_WARM", "off");
    assert_eq!(said(quiet.output().unwrap()), "");
}

/// `velt check` of the program `app` of `dir`, with its packages wanted in the unit, however small it
/// is.
fn check_app(dir: &Path) -> String {
    let app = dir.join("app");
    let mut cmd = velt(&app, &["check", "main.velt"]);
    cmd.env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "always")
        .env("VELT_UNITS_PACKAGES", "all");
    said(output(&mut cmd))
}

/// A program with a package whose version and code are given, beside the one of [`program`].
fn with_package(dir: &Path, version: &str, code: &str) {
    let put = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, version: &str, rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"{version}\"{rest} }};\n")
    };
    put("lib/package.velt", &manifest("lib", version, ""));
    put("lib/src/lib.velt", code);
    let uses = ", dependencies: { lib: { path: \"../lib\" } }";
    put("app/package.velt", &manifest("app", "0.1.0", uses));
    put(
        "app/main.velt",
        &format!("import {{ twice }} from \"lib\";\n{PROGRAM}console.log(twice(2));\n"),
    );
}

const LIB: &str = "export function twice(n: number): number {\n  return n * 2;\n}\n";

/// The unit of std with a program's packages is made as std's is: by one of the commands that lack
/// it, for those after it.
#[test]
fn the_unit_with_the_packages_is_made_by_one_check_that_lacks_it() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    let packages = || {
        let mut all = files(&units, "unit");
        all.retain(|u| u.to_string_lossy().contains('-') && u.file_stem().unwrap().len() > 16);
        all.len()
    };
    let lacks = "no unit on disk with the program's packages";
    with_package(dir, "0.1.0", LIB);
    // An editor's checks, one after another and at once.
    let checks: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|_| s.spawn(|| check_app(dir))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let started = checks.iter().filter(|c| c.contains(STARTED)).count();
    assert_eq!(started, 1, "{checks:#?}");
    until(&units, "no unit with the package", || {
        packages() == 1 && !working(&units)
    });
    let next = check_app(dir);
    assert!(!next.contains(lacks) && !next.contains(STARTED), "{next}");
    // An edit of the program takes the same one.
    let main = dir.join("app/main.velt");
    let text = std::fs::read_to_string(&main).unwrap();
    std::fs::write(&main, format!("{text}console.log(twice(3));\n")).unwrap();
    let next = check_app(dir);
    assert!(!next.contains(lacks) && !next.contains(STARTED), "{next}");
    // Another version of the package has one of its own.
    with_package(dir, "0.2.0", &LIB.replace("* 2", "+ n"));
    assert!(check_app(dir).contains(STARTED));
    until(&units, "none for the new version", || {
        packages() == 2 && !working(&units)
    });
    assert!(files(&units, "mark").is_empty());
}

/// The unit with the packages is damaged: the check goes without units, and has that one made again,
/// also where it builds a generator meanwhile, whose own check lacks nothing.
#[test]
fn a_damaged_unit_with_the_packages_is_made_again() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    let lib = "export class Twice<T> {\n  constructor(private x: T) {}\n  text(): string {\n    return JSON.stringify([this.x, this.x]);\n  }\n}\nexport function twice(n: number): string {\n  return new Twice({ n }).text();\n}\n";
    with_package(dir, "0.1.0", lib);
    assert!(check_app(dir).contains(STARTED));
    let packages = || {
        let mut all = files(&units, "unit");
        all.retain(|u| u.to_string_lossy().contains('-') && u.file_stem().unwrap().len() > 16);
        all
    };
    until(&units, "no unit with the package", || {
        packages().len() == 1 && !working(&units)
    });
    let unit = packages().remove(0);
    std::fs::write(&unit, "no unit").unwrap();
    let damaged = check_app(dir);
    assert!(damaged.contains("refused from disk"), "{damaged}");
    assert!(damaged.contains(STARTED), "{damaged}");
    // The mark is there before its maker works.
    until(&units, "it wasn't made again", || {
        files(&units, "mark").is_empty() && !working(&units)
    });
    let next = check_app(dir);
    assert!(next.contains("loaded from disk"), "{next}");
    assert!(!next.contains(STARTED), "{next}");
}

/// A package that can't be in the unit (a field without a written type is the program's to settle)
/// is tried once a day, and its other version again.
#[test]
fn a_package_that_cannot_be_in_the_unit_is_tried_once() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    let open = format!("{LIB}export class Box {{\n  held = [];\n  size = 1;\n}}\n");
    with_package(dir, "0.1.0", &open);
    assert!(check_app(dir).contains(STARTED));
    until(&units, "nothing says that it can't be made", || {
        let never = |m: &PathBuf| std::fs::read_to_string(m).is_ok_and(|t| t.starts_with("never"));
        files(&units, "mark").iter().any(never) && !working(&units)
    });
    // It stands while the package is this one, however long, and names the reason.
    let month = Duration::from_secs(40 * 24 * 60 * 60);
    let mark = files(&units, "mark").remove(0);
    let file = std::fs::File::options().write(true).open(&mark).unwrap();
    file.set_modified(SystemTime::now() - month).unwrap();
    let next = check_app(dir);
    let (_, why) = next
        .split_once("it can't be made of these packages: ")
        .expect(&next);
    assert!(why.starts_with("one of them "), "{next}");
    // A maker that finds nothing against the packages refuses none (`VELT_UNITS_PACKAGES` is not
    // what the command had): the first says that it failed, for the next command to start one more, and
    // that one's mark goes on to say that one was started.
    with_package(dir, "0.3.0", LIB);
    let mark = units.join("0-0.mark");
    std::fs::write(&mark, "started\n").unwrap();
    let mut none = packages_maker(dir, &units, &mark);
    none.env("VELT_UNITS_PACKAGES", "off");
    said(none.output().unwrap());
    let says = std::fs::read_to_string(&mark).unwrap();
    assert!(says.starts_with("failed\n"), "{says}");
    std::fs::write(&mark, "started again\n").unwrap();
    said(none.output().unwrap());
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), "started again\n");
    std::fs::remove_file(&mark).unwrap();
    with_package(dir, "0.2.0", LIB);
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit for the other version", || {
        with_packages(&units).len() == 1 && !working(&units)
    });
}

/// A maker that can't read std, whose directory was just replaced by an update of velt: the next
/// command starts one more at once, not after the time a mark stands for one that still works.
#[test]
fn a_maker_whose_toolchain_was_replaced_is_started_once_more() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    with_package(dir, "0.1.0", LIB);
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit with the package", || {
        with_packages(&units).len() == 1 && !working(&units)
    });
    let unit = with_packages(&units).remove(0);
    std::fs::remove_file(&unit).unwrap();
    let mark = unit.with_extension("mark");
    std::fs::write(&mark, "started\n").unwrap();
    let mut maker = packages_maker(dir, &units, &mark);
    maker.env("VELT_STD", dir.join("replaced"));
    said(maker.output().unwrap());
    assert!(!unit.exists());
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit again", || {
        unit.is_file() && !working(&units)
    });
}

/// The units with packages in them.
fn with_packages(units: &Path) -> Vec<PathBuf> {
    let mut all = files(units, "unit");
    all.retain(|u| u.file_stem().unwrap().to_string_lossy().contains('-'));
    all
}

/// The maker of the unit whose mark is `mark`, for the program `app` of `dir`, as a check starts it.
fn packages_maker(dir: &Path, units: &Path, mark: &Path) -> Command {
    let mut maker = velt(dir, &["cache", "make-packages-unit", "--mark"]);
    maker
        .arg(mark)
        .arg("--program")
        .arg(dir.join("app/main.velt"))
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", units)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_PACKAGES", "all");
    maker
}

/// The unit is named by what its maker read. One made for a package that was edited since the check
/// that lacked it is the unit of the edited package; that of the package before is made when a
/// check lacks it again.
#[test]
fn a_package_edited_while_its_unit_is_made_has_its_own() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    with_package(dir, "0.1.0", LIB);
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit with the package", || {
        with_packages(&units).len() == 1 && !working(&units)
    });
    let before = with_packages(&units).remove(0);
    std::fs::remove_file(&before).unwrap();
    // The check has started its maker, and the package is edited before that reads it.
    let mark = before.with_extension("mark");
    std::fs::write(&mark, "started\n").unwrap();
    with_package(dir, "0.1.0", &LIB.replace("* 2", "* 20"));
    let ended = packages_maker(dir, &units, &mark).status().unwrap();
    assert!(ended.success());
    let now = with_packages(&units);
    assert!(now.len() == 1 && now[0] != before, "{now:?}");
    assert!(!mark.exists(), "the first one is taken for refused");
    let ran = || {
        let mut cmd = velt(&dir.join("app"), &["run", "main.velt"]);
        cmd.env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_UNITS", "always")
            .env("VELT_UNITS_PACKAGES", "all");
        let out = output(&mut cmd);
        let printed = String::from_utf8_lossy(&out.stdout).replace('\r', "");
        (printed, said(out))
    };
    let (printed, say) = ran();
    assert_eq!(printed, "40\n", "{say}");
    assert!(!say.contains(STARTED), "{say}");
    // The edit is taken back.
    with_package(dir, "0.1.0", LIB);
    let (printed, say) = ran();
    assert_eq!(printed, "4\n", "{say}");
    assert!(say.contains(STARTED), "{say}");
    until(&units, "the first one isn't made again", || {
        before.exists() && !working(&units)
    });
}

/// The program is saved between the command that lacked the unit and the maker, which reads it with a module that
/// has errors: that says nothing of the packages as the command saw them.
#[test]
fn what_a_maker_finds_of_other_packages_is_not_noted_of_these() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    with_package(dir, "0.1.0", LIB);
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit with the package", || {
        with_packages(&units).len() == 1 && !working(&units)
    });
    let unit = with_packages(&units).remove(0);
    std::fs::remove_file(&unit).unwrap();
    let mark = unit.with_extension("mark");
    let broken = "export function broken(): number {\n  return \"text\";\n}\n";
    std::fs::write(dir.join("lib/src/broken.velt"), broken).unwrap();
    let main = dir.join("app/main.velt");
    let good = std::fs::read_to_string(&main).unwrap();
    for first in ["started\n", "started again\n", "started after a slow one\n"] {
        std::fs::write(&mark, first).unwrap();
        let with =
            format!("import {{ broken }} from \"lib/broken\";\n{good}console.log(broken());\n");
        std::fs::write(&main, with).unwrap();
        let maker = packages_maker(dir, &units, &mark).output().unwrap();
        let found = String::from_utf8_lossy(&maker.stderr);
        assert!(
            found.contains("the packages are checked with the program: it has errors"),
            "{found}"
        );
        let left = std::fs::read_to_string(&mark).unwrap_or_default();
        assert_eq!(left, "", "noted of the unit that was asked for");
    }
    // Put back, the next command has it made (it may be there: the maker goes on with each package alone).
    std::fs::write(&main, &good).unwrap();
    let _ = std::fs::remove_file(&unit);
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit again", || {
        unit.is_file() && !working(&units)
    });
}

/// The maker goes no further than the packages: the program's generators don't run a second time,
/// which nobody asked for, and an error of the program is nothing to it.
#[test]
fn the_maker_runs_no_generator_of_the_program() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    with_package(dir, "0.1.0", LIB);
    let gen = "import { InstanceRequest, Output } from \"velt/generate\";\nexport function hello(req: InstanceRequest, out: Output): void {\n  out.line(`return \"hello\";`);\n}\n";
    std::fs::write(dir.join("app/gen.velt"), gen).unwrap();
    let main = "import { twice } from \"lib\";\ndeclare generated(\"./gen\") function hello<T>(): string;\nclass User {}\nconsole.log(hello<User>(), twice(2));\n";
    std::fs::write(dir.join("app/main.velt"), main).unwrap();
    let hosts = |cache: &str| dir.join(cache).join("generate-host");
    // Each in a cache of its own, so that neither finds what the other's generator wrote.
    let mut whole = velt(&dir.join("app"), &["check", "main.velt"]);
    whole
        .env("VELT_BUILD_CACHE", dir.join("whole"))
        .env("VELT_UNITS", "off");
    said(whole.output().unwrap());
    assert!(hosts("whole").is_dir(), "a check runs the generator");
    let mark = units.join("0-0.mark");
    std::fs::write(&mark, "started\n").unwrap();
    let mut maker = packages_maker(dir, &units, &mark);
    maker.env("VELT_BUILD_CACHE", dir.join("made"));
    said(maker.output().unwrap());
    assert_eq!(with_packages(&units).len(), 1);
    assert!(!hosts("made").exists(), "the maker ran a generator");
}

/// A maker killed at work leaves its mark and nothing a check would take for the unit.
#[test]
fn a_killed_maker_of_a_unit_with_packages_leaves_none() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    with_package(dir, "0.1.0", LIB);
    let mark = units.join("killed.mark");
    let mut maker = packages_maker(dir, &units, &mark).spawn().unwrap();
    until(&units, "the maker takes no lock", || working(&units));
    maker.kill().unwrap();
    maker.wait().unwrap();
    assert!(!working(&units), "its lock is held");
    assert!(with_packages(&units).is_empty());
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit with the package", || {
        with_packages(&units).len() == 1 && !working(&units)
    });
}

/// Two programs that import the same of the same packages share one unit; one that imports another
/// module of the package has its own.
#[test]
fn programs_with_the_same_packages_share_their_unit() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    starts(dir, "std");
    made(&units);
    with_package(dir, "0.1.0", LIB);
    std::fs::write(dir.join("lib/src/more.velt"), "export const more = 7;\n").unwrap();
    assert!(check_app(dir).contains(STARTED));
    until(&units, "no unit with the package", || {
        with_packages(&units).len() == 1 && !working(&units)
    });
    let other = "import { twice } from \"lib\";\nasync function run(): Promise<number> {\n  await sleep(1);\n  return twice(21);\n}\nconsole.log(JSON.stringify(await run()));\n";
    std::fs::write(dir.join("app/main.velt"), other).unwrap();
    let second = check_app(dir);
    assert!(!second.contains(STARTED), "{second}");
    assert!(
        !second.contains("no unit on disk with the program's packages"),
        "{second}"
    );
    std::fs::write(
        dir.join("app/main.velt"),
        format!("import {{ more }} from \"lib/more\";\n{other}console.log(more);\n"),
    )
    .unwrap();
    let third = check_app(dir);
    assert!(third.contains(STARTED), "{third}");
    until(&units, "none for the other module", || {
        with_packages(&units).len() == 2 && !working(&units)
    });
}
