//! std's unit, made in the background by the first debug build that lacks it (veltc
//! `driver::units_background`, #7066): one maker, whatever happens to it, and nothing any later
//! command waits for.

mod no_window;
mod test_dir;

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
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_CACHE_WARM", "on")
        .env("VELT_UNITS_SAY", "1")
        // A build repeated for want of memory ([`output`]) builds all of the program again.
        .env("VELT_BUILD_STAMP", "off")
        // CI starts none of its own.
        .env_remove("CI")
        .env("VELT_UNITS", "auto")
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

/// Where a test's units go, and its turn ([`turn`]).
struct Units(PathBuf, #[allow(dead_code)] std::fs::File);

impl std::ops::Deref for Units {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

/// How many of these tests work at once on the machine, whatever processes they are in: a maker takes
/// about 900 MB beside the builds, and CI runs eight copies of this file together.
const AT_ONCE: usize = 2;

/// Waits for one of the turns; it ends with the file.
fn turn() -> std::fs::File {
    let of = |i: usize| {
        let path = std::env::temp_dir().join(format!("velt-units-background-{i}.lock"));
        std::fs::File::create(path).unwrap()
    };
    loop {
        for file in (0..AT_ONCE).map(of) {
            if file.try_lock().is_ok() {
                return file;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The test's directory with the program, and where its units go; `None` on a machine without the
/// memory for a maker, which starts none.
fn program(dir: &Path) -> Option<Units> {
    let turn = turn();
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
    until("a maker beside another stays", || {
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

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(240), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Is a maker at work? The system takes its lock back however it ends.
fn working(units: &Path) -> bool {
    let lock = std::fs::File::create(units.join("making.lock")).unwrap();
    lock.try_lock().is_err()
}

/// Waits for the unit, and for its maker to end.
fn made(units: &Path) -> PathBuf {
    until("no unit was made", || !files(units, "unit").is_empty());
    until("the maker goes on", || {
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
    until("no answer of the maker", || {
        mark().is_none_or(|m| std::fs::read_to_string(m).is_ok_and(|t| t.starts_with("refused")))
    });
    assert!(mark().is_some(), "taken for made");
    until("the maker goes on", || !working(&units));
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
    let mut maker = velt(dir, &["cache", "std-unit", "--mark"]);
    maker
        .arg(&mark)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", &*units)
        .env("VELT_UNITS_MAKE", "1");
    let mut maker = maker.spawn().unwrap();
    until("the maker takes no lock", || working(&units));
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
    until("no answer of the maker", || {
        (mark().and_then(|m| std::fs::read_to_string(m).ok()))
            .is_some_and(|t| t.starts_with("refused"))
    });
    until("the maker goes on", || !working(&units));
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

/// A program the unit saves nothing has none made, and says why when asked; `VELT_UNITS=always` asks
/// nothing of what it costs, and has the unit made that its next build starts from.
#[test]
fn a_small_program_has_none_made_but_when_always_asked() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let Some(units) = program(dir) else { return };
    let small = "async function main() {\n  await sleep(1);\n  console.log(3);\n}\n";
    std::fs::write(dir.join("main.velt"), small).unwrap();
    let not = build(dir, "small");
    assert!(!not.contains(STARTED), "{not}");
    let why = "none is made for this program: it loads ";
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

/// `velt check` of the program `app` of `dir`, with its packages wanted in the unit.
fn check_app(dir: &Path) -> String {
    let app = dir.join("app");
    let mut cmd = velt(&app, &["check", "main.velt"]);
    cmd.env("VELT_BUILD_CACHE", dir.join("cache"))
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
    until("no unit with the package", || {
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
    until("none for the new version", || {
        packages() == 2 && !working(&units)
    });
    assert!(files(&units, "mark").is_empty());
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
    until("nothing says that it can't be made", || {
        let refused =
            |m: &PathBuf| std::fs::read_to_string(m).is_ok_and(|t| t.starts_with("refused"));
        files(&units, "mark").iter().any(refused) && !working(&units)
    });
    let next = check_app(dir);
    assert!(next.contains("could not be made"), "{next}");
    with_package(dir, "0.2.0", LIB);
    assert!(check_app(dir).contains(STARTED));
}
