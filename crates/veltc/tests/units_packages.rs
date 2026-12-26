//! The packages of a program checked with std in one unit, before the program
//! (`VELT_UNITS_PACKAGES`, velt_sema `units::at`, #7066 part B): the program prints and reports
//! what a whole-program build of it does, and the unit kept on disk serves an edit of the program
//! and no edit of a package or of what the program changes in one. `all` puts packages in the unit
//! whose files can be edited, as these are; `1` only those of the package store.

mod no_window;
mod test_dir;

use std::path::Path;

// What a package's code says is tested over a unit made and over one loaded from disk: the second has
// only what was saved of it (`check_programs`).

const LIB: &str = r#"import { helper } from "./helper";

export class Box {
  n = 0;
}

declare const __NAME__: string;

export function named(): string {
  return __NAME__ + helper(1);
}

/** Counts in a variable of its own: the closure stays on the task that made it. */
export function counter(): () => Promise<number> {
  const box = new Box();
  return async () => {
    box.n += 1;
    await sleep(1);
    return box.n;
  };
}

export interface Shape {
  area(): number;
  grow(by: number): void;
}

export class Square implements Shape {
  constructor(private side: number) {}
  area(): number {
    return this.side * this.side;
  }
  grow(by: number) {
    this.side += by;
  }
}

export function total(shapes: Shape[]): number {
  let sum = 0;
  for (const s of shapes) {
    s.grow(1);
    sum += s.area();
  }
  return sum;
}
"#;

const APP: &str = r#"import { counter, named, Square, total } from "lib";

// Never called, which the load warns of: said once, also when the check loads the program again.
function main() {}

const count = counter();
await count();
console.log(named(), await count(), total([new Square(1), new Square(2)]));
"#;

/// A program `app` with the package `lib`, whose name constant is `name`.
fn write(dir: &Path, name: &str, helper: &str, app: &str) {
    let put = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    put("lib/package.velt", &manifest("name: \"lib\""));
    put("lib/src/lib.velt", LIB);
    put(
        "lib/src/helper.velt",
        &format!("export function helper(n: number): number {{\n  return {helper};\n}}\n"),
    );
    put(
        "app/package.velt",
        &manifest(&format!(
            "name: \"app\", define: {{ __NAME__: '\"{name}\"' }}, dependencies: {{ lib: {{ path: \"../lib\" }} }}"
        )),
    );
    put("app/main.velt", app);
}

/// How a program is run: whole, or by units with `VELT_UNITS_PACKAGES` and whether a unit that
/// isn't on disk is made.
#[derive(Clone, Copy)]
enum How {
    Whole,
    Units { packages: &'static str, make: bool },
}

const ALL: How = How::Units {
    packages: "all",
    make: true,
};

struct Ran {
    out: String,
    /// What it says besides the `velt-units:` lines.
    err: String,
    /// How many times a unit came from disk.
    loaded: usize,
    ok: bool,
    said: String,
}

/// `velt run` of the program, whole or with its packages in std's unit.
fn run(dir: &Path, how: How) -> Ran {
    run_as(dir, how, &["run", "main.velt"])
}

/// [`run`] with the command `args`.
fn run_as(dir: &Path, how: How, args: &[&str]) -> Ran {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "off")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove("VELT_UNITS_DECODE_TRACE")
        // A write to the finished unit fails the build instead of being counted.
        .env("VELT_UNITS_FREEZE", "panic");
    if let How::Units { packages, make } = how {
        cmd.env("VELT_UNITS", "2")
            .env("VELT_UNITS_PACKAGES", packages)
            .env("VELT_UNITS_DISK", dir.join("units"));
        if make {
            cmd.env("VELT_UNITS_MAKE", "1");
        }
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let err = said.lines().filter(|l| !l.starts_with("velt-units:"));
    Ran {
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: err.collect::<Vec<_>>().join("\n"),
        loaded: said.matches("std's unit loaded from disk").count(),
        ok: out.status.success(),
        said,
    }
}

/// Runs the program both ways: the same output and errors. Gives the run by units.
fn same(dir: &Path, how: How) -> Ran {
    let whole = run(dir, How::Whole);
    let units = run(dir, how);
    assert_eq!(
        (whole.out, whole.err, whole.ok),
        (units.out.clone(), units.err.clone(), units.ok),
        "by units:\n{}",
        units.said
    );
    assert!(
        !units.said.contains("built whole-program"),
        "{}",
        units.said
    );
    units
}

#[test]
fn the_unit_with_the_packages_serves_edits_of_the_program_alone() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let first = same(dir, ALL);
    assert!(first.ok && first.loaded == 0, "{}", first.said);
    assert_eq!(first.out, "a2 2 13\n");

    // The program's edit: the unit serves it.
    write(
        dir,
        "a",
        "n + 1",
        &APP.replace("new Square(2)", "new Square(3)"),
    );
    let edited = same(dir, ALL);
    assert!(edited.loaded == 1, "{}", edited.said);
    assert_eq!(edited.out, "a2 2 20\n");

    // An edit of the package, and one of the constant the program defines in it.
    write(dir, "a", "n + 2", APP);
    let package = same(dir, ALL);
    assert!(package.loaded == 0, "{}", package.said);
    assert_eq!(package.out, "a3 2 13\n");
    write(dir, "b", "n + 2", APP);
    let defined = same(dir, ALL);
    assert!(defined.loaded == 0, "{}", defined.said);
    assert_eq!(defined.out, "b3 2 13\n");
}

/// The program hands a closure the package made to another task: the error is the one of a
/// whole-program check, with its place in the package.
#[test]
fn a_package_s_closure_that_leaves_its_task_is_refused_by_units_too() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = "import { counter } from \"lib\";\n\nconst count = counter();\nconst task = spawn(count());\nconsole.log(await count(), await task);\n";
    write(dir, "a", "n", app);
    let refused = same(dir, ALL);
    assert!(!refused.ok, "{}", refused.out);
    let message = "this async closure modifies captured `box`, so it must stay on the task";
    assert!(refused.err.contains(message), "{}", refused.err);
    // From the unit on disk too.
    let again = same(dir, ALL);
    assert!(
        again.loaded > 0 && again.err.contains(message),
        "{}",
        again.said
    );
}

/// A program in the package's own directory names its files by their paths, so the package imports
/// a module of the program: std's unit is std's alone then.
#[test]
fn a_program_that_names_a_package_s_file_by_its_path_is_checked_with_std_s_unit_alone() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = "import { helper } from \"../lib/src/helper\";\nimport { named } from \"lib\";\n\nconsole.log(named(), helper(4));\n";
    write(dir, "a", "n * 2", app);
    let first = same(dir, ALL);
    assert_eq!(first.out, "a2 8\n", "{}", first.said);
}

/// The unit files there are, with when each was written.
fn units(dir: &Path) -> Vec<(String, std::time::SystemTime)> {
    let mut all: Vec<_> = (std::fs::read_dir(dir.join("units")).unwrap().flatten())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata()))
        .filter(|(name, _)| name.ends_with(".unit"))
        .map(|(name, m)| (name, m.unwrap().modified().unwrap()))
        .collect();
    all.sort();
    all
}

/// Two packages of one name and version with different code, as two registries may serve them, over one
/// cache: each has a unit of its own, and a program gets what a whole build of it gives.
#[test]
fn a_package_of_the_same_name_and_version_with_other_code_has_its_own_unit() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let ours = same(dir, ALL);
    assert_eq!((ours.out.as_str(), ours.loaded), ("a2 2 13\n", 0));
    let made = units(dir);

    write(dir, "a", "n + 5", APP);
    let theirs = same(dir, ALL);
    assert_eq!(theirs.out, "a6 2 13\n", "{}", theirs.said);
    assert_eq!(theirs.loaded, 0, "{}", theirs.said);
    let both = units(dir);
    assert_eq!(both.len(), made.len() + 1, "{both:?}");

    // Each again from its own, neither made anew.
    write(dir, "a", "n + 1", APP);
    let again = same(dir, ALL);
    assert_eq!((again.out.as_str(), again.loaded), ("a2 2 13\n", 1));
    write(dir, "a", "n + 5", APP);
    let again = same(dir, ALL);
    assert_eq!((again.out.as_str(), again.loaded), ("a6 2 13\n", 1));
    assert_eq!(units(dir).len(), both.len());
}

/// A package whose files can be edited (here a path dependency) is never in the unit: it is
/// checked with the program over std's unit, which an edit of it leaves as it is.
#[test]
fn a_package_that_can_be_edited_is_checked_with_the_program_over_std_s_unit() {
    let stored = |make| How::Units {
        packages: "1",
        make,
    };
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let first = same(dir, stored(true));
    assert_eq!((first.ok, first.loaded), (true, 0), "{}", first.said);
    let made = units(dir);
    assert_eq!(made.len(), 1, "{made:?}");

    write(dir, "a", "n + 2", APP);
    let edited = same(dir, stored(false));
    assert_eq!(edited.loaded, 1, "{}", edited.said);
    assert_eq!(edited.out, "a3 2 13\n");
    // An error in it is reported as in a whole check.
    write(dir, "a", "n.nothing", APP);
    let refused = same(dir, stored(false));
    assert!(!refused.ok && refused.loaded == 1, "{}", refused.said);
    assert!(refused.err.contains("helper.velt"), "{}", refused.err);
    assert_eq!(units(dir), made);
}

/// No check waits for the unit with the packages to be made: until it is there they are checked
/// with the program over std's unit, and nothing is written.
#[test]
fn a_check_without_the_packages_unit_on_disk_goes_on_with_std_s() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let std_alone = How::Units {
        packages: "0",
        make: true,
    };
    assert!(same(dir, std_alone).ok);
    let made = units(dir);
    let waits_not = How::Units {
        packages: "all",
        make: false,
    };
    let ran = same(dir, waits_not);
    assert_eq!((ran.ok, ran.loaded), (true, 1), "{}", ran.said);
    let said = "no unit on disk with the program's packages: checked over std's unit";
    assert!(ran.said.contains(said), "{}", ran.said);
    assert_eq!(units(dir), made);
}

/// The programs of `units_packages_programs/kinds` over the package `lib.velt` there, each asking the
/// package's code for something only the whole program knows, with why its packages are checked
/// with it instead of in std's unit (`units::fit`). Those without a reason change nothing there.
const PROGRAMS: &[(&str, Option<&str>)] = &[
    ("anyf", Some("it makes an `any` of a function that throws")),
    ("del", Some("it deletes a property")),
    ("ext", None),
    ("freeze", Some("it freezes a type")),
    ("genthrow", None),
    ("getset", Some("it has a literal with accessors as data")),
    ("overrides", EXTENDS),
    ("proxies", VIEWS),
    ("shape", None),
    ("sink", IMPLEMENTS),
    ("stores_async", STORES),
    ("stores_caught", STORES),
    ("stores_clean", IMPLEMENTS),
    ("stores_field", STORES),
    ("stores_gen", STORES),
    ("stores_generic", STORES),
    ("stores_iface", IMPLEMENTS),
    ("stores_map", STORES),
    ("stores_narrow", STORES),
    ("stores_stored", STORES),
    ("stores_sync", STORES),
    ("stores_wait", STORES),
    ("task", None),
];

const CONVERTS: Option<&str> =
    Some("one of them converts a function to a type with other parameters");
const EXTENDS: Option<&str> = Some("it extends a package's class");
const IMPLEMENTS: Option<&str> = Some("it implements an interface a package calls through");
const PROXIES: Option<&str> = Some("it makes proxies");
/// Found first of a program whose proxies are seen as another type.
const VIEWS: Option<&str> = Some("it sees objects as other types");
const STORES: Option<&str> = Some("it stores what throws in a function type of one");

/// Why the packages of a program run by units were checked with it, if they were.
fn left_out(ran: &Ran) -> Vec<&str> {
    (ran.said.lines())
        .filter_map(|l| l.split_once("are checked with the program: "))
        .map(|(_, why)| why)
        .collect()
}

/// Runs the programs of `folder` whole and by units: the same output, errors and exit, and the
/// packages left out of the unit for the reason expected alone.
fn check_programs(folder: &str, programs: &[(&str, Option<&str>)]) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/units_packages_programs")
        .join(folder);
    let files = (std::fs::read_dir(&from).unwrap())
        .filter(|e| e.as_ref().unwrap().path().is_file())
        .count();
    assert_eq!(files, programs.len() + 1, "a program without its reason");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for (name, why) in programs {
        let program = from.join(format!("{name}.velt"));
        std::fs::copy(program, dir.join("app/main.velt")).unwrap();
        for from in ["made", "loaded"] {
            let ran = same(dir, ALL);
            assert!(!ran.out.is_empty() || !ran.ok, "{name}: {}", ran.said);
            assert_eq!(
                left_out(&ran),
                Vec::from_iter(*why),
                "{name}, {from}: {}",
                ran.said
            );
        }
    }
}

#[test]
fn what_a_program_changes_for_a_package_is_as_in_a_whole_check() {
    check_programs("kinds", PROGRAMS);
}

/// A package that writes to a record, which an object of the program refuses.
#[test]
fn an_object_that_refuses_a_package_s_write_does_by_units_too() {
    let why = Some("it has records that refuse a write");
    check_programs("records", &[("rec", why)]);
}

/// Subclasses of a package's classes: the package's code calls the program's methods, setters and
/// defaults, what they throw leaves it, and what they change of its arguments it sees changed.
#[test]
fn a_package_s_code_calls_what_a_program_s_subclasses_override() {
    let names = ["defaults", "generic", "throws", "writes"];
    check_programs("classes", &names.map(|n| (n, EXTENDS)));
}

/// A package's call whose argument may be `undefined` takes the default of the method that runs. The
/// call holds the package's own, so a program that gives another has its packages checked with it.
#[test]
fn a_package_s_argument_that_may_be_undefined_takes_the_override_s_default() {
    let programs = [
        ("other", Some("it gives a method of one another default")),
        ("same", EXTENDS),
        // Refused whole: the package calls the method that is overridden.
        ("generic", EXTENDS),
    ];
    check_programs("maybe", &programs);
}

/// Packages that make functions of an `any`, or give a function a type with other parameters: what
/// that takes is known of the whole program, so they are never in std's unit.
#[test]
fn packages_that_convert_functions_are_checked_with_the_program() {
    refuse_programs("converts", &["functions", "iterables", "objects"]);
    refuse_programs("fnany", &["main"]);
}

/// Runs the programs of `folder` whole and by units, whose package is refused in std's unit: it does
/// what it does whole.
fn refuse_programs(folder: &str, programs: &[&str]) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/units_packages_programs")
        .join(folder);
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for name in programs {
        let program = from.join(format!("{name}.velt"));
        std::fs::copy(program, dir.join("app/main.velt")).unwrap();
        let ran = same(dir, ALL);
        let refused = "are checked with the program: one of them";
        assert!(ran.ok && ran.said.contains(refused), "{name}: {}", ran.said);
        assert!(
            units(dir).iter().all(|(u, _)| !u.contains('-')),
            "a unit is kept"
        );
    }
}

/// What a package's code says is matched with what the program's does: a constructor that calls a
/// method the program overrides, a member that is protected, a field written through a type
/// parameter the program gives a struct for. The last two are errors, whole and by units.
#[test]
fn what_a_package_s_code_notes_counts_for_the_program() {
    let programs = [
        ("filled", None),
        // An error of the program's own bodies: the first check's answer.
        ("protected", None),
        ("stored", Some("it has errors")),
        ("struct", Some("it has errors")),
        ("unset", EXTENDS),
    ];
    check_programs("notes", &programs);
}

/// A package's function reads a field on both sides of a call through an interface, which the
/// program's method changes it in: the function doesn't promise that its parameter stays as it is,
/// and an optimized build reads the field again.
#[test]
fn a_method_through_a_package_s_interface_may_change_its_object() {
    check_programs("meter", &[("main", IMPLEMENTS)]);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/units_packages_programs/meter");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = std::fs::read_to_string(from.join("main.velt")).unwrap();
    write(dir, "a", "n", &app);
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for how in [How::Whole, ALL] {
        let ran = run_as(dir, how, &["run", "--release", "main.velt"]);
        assert_eq!(ran.out, "0,2,4 4 4,7,10;10 10\n", "{}", ran.said);
    }
}

/// What the unit's own passes use up or its passes over all of the program number: how a package
/// spells a union, which a message lists in the first spelling's order, and code for the
/// graphics card.
#[test]
fn what_a_package_s_check_numbers_and_spells_is_the_program_s() {
    let why = Some("one of them has functions for the graphics card");
    check_programs("unions", &[("inline", None), ("declared", None)]);
    check_programs("gpu", &[("two", why)]);
}

/// A field whose type is found from its initializer, in a class of a package.
#[test]
fn a_package_s_field_without_a_written_type_has_the_one_it_is_given() {
    let why = Some("one of them has fields without a written type");
    check_programs("fields", &[("read", why), ("given", why)]);
}

/// A package's generic functions write what they are given as JSON: a `toJSON` or a getter of the
/// program's that throws is caught where the function is called, as in Node, with the package's bodies
/// from the unit. The functions were checked before there was such a type, so each says it asked.
#[test]
fn what_a_program_s_objects_throw_as_json_leaves_a_package_s_function() {
    let names = ["classes", "getters", "quiet", "uncaught"];
    check_programs("json", &names.map(|n| (n, None)));
}

/// Object types that a package and the program both have, where the program's objects have more
/// properties: none is lost, and what is refused whole is refused by units.
#[test]
fn objects_of_a_type_a_package_has_too_keep_their_properties() {
    let programs = [
        ("any", VIEWS),
        ("generic", Some("it leaves out a spread's field")),
        ("refused", Some("it has errors")),
        ("extended", Some("it has errors")),
        ("listed", Some("it extends a package's object type")),
    ];
    check_programs("shapes", &programs);
}

/// A program that has an object type's values copied to a package's type is refused for a write to that
/// field in the package, in a function nobody calls too.
#[test]
fn a_package_s_uncalled_function_counts_as_a_whole_check_counts_it() {
    let programs = [
        ("called", Some("it has errors")),
        ("uncalled", Some("it has errors")),
    ];
    check_programs("copies", &programs);
}

/// A package's top-level statements run once, before the program's, and not at all for a program that
/// takes only its types.
#[test]
fn a_package_s_top_level_statements_run_once() {
    check_programs("starts", &[("once", None), ("types", None)]);
}

/// A record cast to an object type that a package's functions take: a view of it, or an object built
/// from its entries.
#[test]
fn a_record_cast_to_a_package_s_type_is_what_it_is_whole() {
    let programs = [
        ("built", Some("it builds an object of a record's entries")),
        ("viewed", VIEWS),
    ];
    check_programs("entries", &programs);
}

/// Keys an object has that its type lacks: given by the package, which is for the program to know, and
/// given by the program to objects whose values the package lists.
#[test]
fn keys_a_type_lacks_are_there_for_a_package_and_from_one() {
    let why = Some("one of them gives an object a key its type lacks");
    check_programs("keys", &[("marked", why)]);
    check_programs("values", &[("plain", None), ("more", None)]);
}

/// A package calls a static member through the `constructor` of an `any`.
#[test]
fn a_package_reaches_the_static_members_of_a_value_s_class() {
    let why = Some("it reaches a class's static members through an `any`");
    check_programs("statics", &[("reached", why)]);
}

/// Small programs with a package each, by what was wrong of it by units once.
#[test]
fn programs_that_differed_by_units_do_what_they_do_whole() {
    for (folder, why) in [
        ("e3", CONVERTS),
        ("r10", STORES),
        ("r11", STORES),
        ("r12", STORES),
        ("r13", STORES),
        ("r8", STORES),
        ("r9", STORES),
        ("s2", VIEWS),
        ("s4", EXTENDS),
        ("t1", EXTENDS),
        ("t10", PROXIES),
        ("t11", IMPLEMENTS),
        ("t12", None),
        ("t2", EXTENDS),
        ("t3", EXTENDS),
        ("t4", EXTENDS),
        ("t5", EXTENDS),
        ("t6", EXTENDS),
        ("t7", EXTENDS),
        ("t8", EXTENDS),
        ("t9", PROXIES),
    ] {
        check_programs(&format!("review/{folder}"), &[("main", why)]);
    }
}

/// Fields without a written type whose types are a package's, of the unit, and the program's own:
/// both are found again by name in the next round.
#[test]
fn an_inferred_field_has_a_type_of_a_package_or_of_the_program() {
    let app = APP.replace("import { ", "import { Box, Shape, ").replace(
        "// Never called",
        r#"function boxed(n: number): Box {
  const b = new Box();
  b.n = n;
  return b;
}
function square(side: number): Square {
  return new Square(side);
}
function shapes(): Shape[] {
  return [square(3)];
}
class Side {
  constructor(public n: number) {}
  area(): number {
    return this.n * this.n;
  }
}
function side(n: number): Side {
  return new Side(n);
}
class Table {
  box = boxed(4);
  own = side(5);
  all = shapes();
}
const t = new Table();
console.log(t.box.n, t.own.area(), total(t.all));

// Never called"#,
    );
    let dir = test_dir::TestDir::new();
    write(dir.path(), "a", "n + 1", &app);
    for loaded in [false, true] {
        let ran = same(dir.path(), ALL);
        assert!(ran.ok && (ran.loaded > 0) == loaded, "{}", ran.said);
        assert_eq!(ran.out, "4 25 16\na2 2 13\n");
    }
}

/// A package's functions write, add and serialize objects of its class, of which the program has
/// subclasses that change how: what their bodies found of the package alone is asked again.
const BASE: &str = r#"export class D {
  constructor(public n: number) {}
}
export function concat(d: D): string {
  return "" + d;
}
export function shown(d: D): string {
  return `${d}`;
}
export function all<T>(ds: T[]): string {
  return `${ds}`;
}
export function read(d: D): string {
  try {
    return "read " + d.n;
  } catch (e) {
    return "caught " + String(e);
  }
}
export function json(ds: D[]): string {
  try {
    return JSON.stringify(ds);
  } catch (e) {
    return "caught " + String(e);
  }
}
"#;

/// Programs over [`BASE`], what they print, as Node does, and why their packages are checked with
/// them.
const SUBCLASSES: [(&str, &str, Option<&str>); 4] = [
    (
        "class E extends D {\n  valueOf(): number {\n    return this.n;\n  }\n}\n\
         console.log(concat(new E(4)), concat(new D(1)));\n",
        "4 [object Object]\n",
        EXTENDS,
    ),
    (
        "class E extends D {\n  [Symbol.toPrimitive](hint: string): string {\n    return hint + this.n;\n  }\n}\n\
         console.log(concat(new E(4)), shown(new E(5)), all<D>([new E(6)]));\n",
        "default4 string5 string6\n",
        EXTENDS,
    ),
    (
        "class E extends D {\n  toJSON(): number {\n    if (this.n > 1) {\n      throw new RangeError(\"n\");\n    }\n    return 7;\n  }\n}\n\
         console.log(json([new E(1)]), json([new E(2)]));\n",
        "[7] caught RangeError: n\n",
        EXTENDS,
    ),
    (
        "const p = new Proxy(new D(1), {\n  get(t: any, k: any): any {\n    throw new RangeError(\"g\");\n  },\n}) as D;\n\
         console.log(read(p), read(new D(2)));\n",
        "caught RangeError: g read 2\n",
        PROXIES,
    ),
];

#[test]
fn a_package_s_bodies_know_the_methods_the_program_s_subclasses_declare() {
    let mut wrong = String::new();
    for (app, prints, why) in SUBCLASSES {
        let dir = test_dir::TestDir::new();
        let app = format!("import {{ all, concat, D, json, read, shown }} from \"lib\";\n{app}");
        write(dir.path(), "a", "n", &app);
        std::fs::write(dir.path().join("lib/src/lib.velt"), BASE).unwrap();
        for how in [How::Whole, ALL] {
            let ran = run(dir.path(), how);
            let why = why.filter(|_| !matches!(how, How::Whole));
            if ran.out != prints
                || ran.said.contains("whole-program")
                || left_out(&ran) != Vec::from_iter(why)
            {
                wrong += &format!("{app}\n{}\n{}\n", ran.out, ran.said);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A package's functions change the arrays and objects they are given, or keep them: whether one may be
/// frozen is for the program that gives it to say.
const ARRAYS: &str = r#"export function pushed(xs: number[]): string {
  try {
    xs.push(3);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function set(xs: number[]): string {
  try {
    xs[0] = 9;
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function sorted(xs: number[]): string {
  try {
    xs.sort((a, b) => b - a);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function added<T>(xs: T[], x: T): string {
  try {
    xs.push(x);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export class Kept {
  constructor(public xs: number[]) {}
  add(): string {
    try {
      this.xs.push(4);
    } catch (e) {
      return "caught " + (e instanceof TypeError);
    }
    return "done";
  }
}
export interface Row {
  n: number;
}
export function put(o: Row, k: string): string {
  const c: any = o;
  try {
    c[k] = 7;
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function kept(o: Row): string {
  const c = o;
  const all: Row[] = [];
  try {
    all.push(c);
    const first = all[0];
    first.n = 8;
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
export function held(o: { xs: number[] }): string {
  try {
    o.xs.push(5);
  } catch (e) {
    return "caught " + (e instanceof TypeError);
  }
  return "done";
}
"#;

#[test]
fn a_package_s_bodies_test_what_the_program_freezes() {
    let dir = test_dir::TestDir::new();
    let uses = "console.log(pushed(xs), xs.length);\nconsole.log(set(xs), xs[0]);\n\
                console.log(sorted(xs), xs[0]);\nconsole.log(added(xs, 4), xs.length);\n\
                console.log(new Kept(xs).add(), xs.length);\nconsole.log(held({ xs }), xs.length);\n\
                console.log(put(row, \"n\"), row.n);\nconsole.log(kept(row), row.n);\n";
    let app = |freeze: &str| {
        format!("import {{ added, held, Kept, kept, pushed, put, set, sorted }} from \"lib\";\nconst xs: number[] = [1, 2];\nconst row = {{ n: 1 }};\n{freeze}{uses}")
    };
    write(dir.path(), "a", "n", &app(""));
    std::fs::write(dir.path().join("lib/src/lib.velt"), ARRAYS).unwrap();
    // The unit is made for a program that freezes nothing.
    let free = same(dir.path(), ALL);
    assert!(left_out(&free).is_empty(), "{}", free.said);
    assert_eq!(
        free.out,
        "done 3\ndone 9\ndone 9\ndone 4\ndone 5\ndone 6\ndone 7\ndone 8\n"
    );
    std::fs::write(
        dir.path().join("app/main.velt"),
        app("Object.freeze(xs);\nObject.freeze(row);\n"),
    )
    .unwrap();
    let frozen = same(dir.path(), ALL);
    let caught = "caught true 2\ncaught true 1\ncaught true 1\ncaught true 2\ncaught true 2\ncaught true 2\n\
                  caught true 1\ncaught true 1\n";
    assert_eq!(frozen.out, caught, "{}", frozen.said);
    // Its packages' bodies are the program's own, over std's unit.
    assert_eq!(left_out(&frozen), ["it freezes a type"], "{}", frozen.said);
}

/// An error the program's own code causes in a package's body, which more than one pass asks for
/// again, is told once.
#[test]
fn an_error_in_a_package_s_body_is_told_once() {
    let dir = test_dir::TestDir::new();
    let app = "import { put } from \"lib\";\nconst row = { n: 1 };\nObject.freeze(row);\n\
               console.log(put(row), row.n);\n";
    write(dir.path(), "a", "n", app);
    let lib = "export interface Row {\n  n: number;\n}\nexport function put(o: Row): string {\n  \
               const all: Row[] = [];\n  try {\n    all.push(o);\n    all[0].n = 8;\n  } catch (e) {\n    \
               return \"caught\";\n  }\n  return \"done\";\n}\n";
    std::fs::write(dir.path().join("lib/src/lib.velt"), lib).unwrap();
    let ran = same(dir.path(), ALL);
    assert!(!ran.ok, "{}", ran.said);
    assert_eq!(ran.err.matches("error:").count(), 1, "{}", ran.said);
}

/// A function of a package that the program doesn't reach is checked all the same, so what it calls
/// as a method counts (`units::has_code`): here a `run` no code reached calls, for which a list of
/// functions read by a key is refused.
#[test]
fn what_an_unreached_function_of_a_package_calls_counts() {
    let app = r#"import { named } from "lib";

class Counter {
  count = 0;
  run(): number {
    this.count += 1;
    return this.count;
  }
}
type Job = { name: string; run: () => number };
const jobs: Job[] = [];
function add(name: string, run: () => number): void {
  jobs.push({ name, run });
}
add(named(), () => 7);
const key: "run" | "name" = "run";
for (const job of jobs) {
  console.log(typeof job[key]);
}
console.log(new Counter().run());
"#;
    let calls = "export interface Runs { run(): number }\n\
                 export function started(r: Runs): number { return r.run(); }\n";
    for (helper, refused) in [("", false), (calls, true)] {
        let dir = test_dir::TestDir::new();
        let helper = format!("export function helper(n: number): number {{ return n; }}\n{helper}");
        write(dir.path(), "lib", "n", app);
        std::fs::write(dir.path().join("lib/src/helper.velt"), helper).unwrap();
        let ran = same(dir.path());
        assert_eq!(ran.ok, !refused, "{}{}", ran.out, ran.err);
        let why = "a method named `run` may use `this`";
        assert_eq!(ran.err.contains(why), refused, "{}", ran.err);
    }
}

/// What a package converts an `any` to is for the program's objects too: asserted, or as the
/// parameter of a function the program calls through `any`.
#[test]
fn a_package_converts_the_program_s_objects() {
    let programs = ["asserted", "called", "generic"].map(|n| (n, IMPLEMENTS));
    check_programs("anys", &programs);
}

/// What a package's bodies note and only the program decides: a write through its interface that a
/// class of the program has no setter for, a change of an array the program converts, and an
/// assertion taking a union's member that the program alone makes.
#[test]
fn what_a_package_leaves_open_is_settled_with_the_program() {
    let errors = Some("it has errors");
    let programs = [
        ("adapted", errors),
        ("getter", errors),
        ("literal", errors),
        ("member", None),
        ("part", errors),
    ];
    check_programs("settled", &programs);
}

/// A package calls an interface that the program implements: what the method does decides whether an
/// element may be borrowed over the call and what a lock is held around. And the program changes a
/// constant that another one of the package read.
#[test]
fn what_a_program_puts_behind_a_package_s_interface_counts() {
    let programs = [
        ("borrow", IMPLEMENTS),
        ("constant", Some("it keeps or changes a constant of one")),
        ("locked", Some("it has errors")),
    ];
    check_programs("open", &programs);
}

/// A whole check has checked every function of a package, whether or not the program calls it: what
/// one the program doesn't reach calls and casts counts with the package in the unit too.
#[test]
fn what_an_unreached_function_of_a_package_does_counts() {
    let programs = [("called", Some("it has errors")), ("cast", VIEWS)];
    check_programs("unreached", &programs);
}

/// A program that loads `velt/ops` makes the operators of all types throw what those of one do: so
/// do a package's functions that use one, checked before the program.
#[test]
fn what_a_package_s_operators_throw_is_the_program_s_to_say() {
    let programs = [
        ("caught", None),
        ("never", Some("it has errors")),
        ("own", None),
    ];
    check_programs("operators", &programs);
}

/// A package takes a lock and makes text or JSON of the program's object while it holds it, or reads
/// or writes a member through an `any`: what that runs may not use module state, which only the
/// program's check can tell.
#[test]
fn what_a_package_runs_under_a_lock_uses_no_module_state_of_the_program() {
    let errors = Some("it has errors");
    let programs = [
        ("getter", errors),
        ("json", errors),
        ("literal", errors),
        ("own", None),
        ("part", errors),
        ("read", errors),
        ("setter", errors),
        ("text", errors),
        ("write", errors),
    ];
    check_programs("locks", &programs);
}

/// Servers and other programs give a package functions, or nothing it calls: the rules that send a
/// program's packages out of the unit leave these in.
#[test]
fn programs_as_people_write_them_keep_their_packages_in_the_unit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    for program in [
        "http_hello.velt",
        "todo_api.velt",
        "apps/chat/demo.velt",
        "apps/hono-ssr/demo.velt",
        "apps/notes-cli/demo.velt",
        "apps/redis-clone/demo.velt",
        "apps/shop-api/demo.velt",
        "apps/ssr-blog/demo.velt",
        "apps/todo-api/src/main.velt",
    ] {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("check")
            .arg(root.join(program))
            .current_dir(&root)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_PACKAGES", "all")
            .env("VELT_UNITS_DISK", dir.join("units"))
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_UNITS_SAY", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{program}: {said}");
        let left_out = said.contains("are checked with the program");
        assert!(
            !left_out && said.contains("std's unit"),
            "{program}: {said}"
        );
    }
}
