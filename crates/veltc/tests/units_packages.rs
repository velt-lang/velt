//! The packages of a program checked with std in one unit, before the program
//! (`VELT_UNITS_PACKAGES`, velt_sema `units::at`, #7066 part B): the program prints and reports
//! what a whole-program build of it does, and the unit kept on disk serves an edit of the program
//! and no edit of a package or of what the program changes in one. `all` puts every package in the
//! unit; `1` those that may be in it by themselves.

mod no_window;
mod test_dir;
mod units_packages_ways;

use units_packages_ways::*;

/// Only the package puts bytes in an `any`. Its caller must still get the byte array's methods.
#[test]
fn a_buffer_boxed_only_in_a_package_has_its_own_text() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(
        dir,
        "a",
        "n",
        r#"import { boxed } from "lib";
const b = boxed();
console.log(String(b), b.toString("hex"), b.toString("base64"));
"#,
    );
    std::fs::write(
        dir.join("lib/src/lib.velt"),
        r#"export function boxed(): any { return Buffer.from("hi"); }"#,
    )
    .unwrap();
    let ran = same(dir, ALL);
    assert!(ran.ok, "{}", ran.said);
    assert_eq!(ran.out, "hi 6869 aGk=\n");
    let again = run(dir, ALL);
    assert!(again.ok && again.loaded > 0, "{}", again.said);
    assert_eq!(again.out, ran.out);
}

/// Only the package writes through an `any`, and only the program makes the empty objects it is
/// given: they take the keys, as in a build of the whole (#8399).
#[test]
fn an_empty_object_of_the_program_takes_the_keys_a_package_writes() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(
        dir,
        "a",
        "n",
        r#"import { fill } from "lib";
let o: any = {};
console.log(JSON.stringify(fill(o, ["one", "three"])), JSON.stringify(fill({}, ["x"])));
"#,
    );
    std::fs::write(
        dir.join("lib/src/lib.velt"),
        r#"export function fill(target: any, names: string[]): any {
  for (const n of names) target[n] = n.length;
  target.named = true;
  return target;
}
"#,
    )
    .unwrap();
    let ran = same(dir, ALL);
    assert!(ran.ok, "{}", ran.said);
    let both = "{\"one\":3,\"three\":5,\"named\":true} {\"x\":1,\"named\":true}\n";
    assert_eq!(ran.out, both);
    let again = run(dir, ALL);
    assert!(again.ok && again.loaded > 0, "{}", again.said);
    assert_eq!(again.out, ran.out);
}

/// A package gives the program's objects keys, through constants that name the object and through a
/// type parameter: it is checked ahead of the program all the same, and the objects keep the keys.
#[test]
fn a_package_that_gives_named_objects_keys_is_checked_ahead() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(
        dir,
        "a",
        "n",
        r#"import { mark, put, tag } from "lib";
const row = { n: 1 };
const other = { name: "x" };
console.log(put(row, "late"), (row as any).late, JSON.stringify(row));
console.log(tag(other, "seen"), (other as any).seen, JSON.stringify(other));
const last = { n: 2 };
mark(last);
console.log(JSON.stringify(last));
"#,
    );
    std::fs::write(
        dir.join("lib/src/lib.velt"),
        r#"export interface Row {
  n: number;
}
export function put(o: Row, k: string): string {
  const c: any = o;
  c[k] = 7;
  return Object.keys(c).join();
}
export function tag<T>(o: T, k: string): string {
  (o as any)[k] = true;
  return Object.keys(o as any).join();
}
export function mark(o: Row): void {
  const c: any = o;
  c.marked = "yes";
}
"#,
    )
    .unwrap();
    let ran = same(dir, ALL);
    assert!(ran.ok, "{}", ran.said);
    let all = "n,late 7 {\"n\":1,\"late\":7}\nname,seen true {\"name\":\"x\",\"seen\":true}\n\
               {\"n\":2,\"marked\":\"yes\"}\n";
    assert_eq!(ran.out, all);
    assert!(left_out(&ran).is_empty(), "{}", ran.said);
    let again = run(dir, ALL);
    assert!(again.ok && again.loaded > 0, "{}", again.said);
    assert_eq!(again.out, ran.out);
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

/// While a package is edited (here a path dependency) no unit has it as it is: it is checked with
/// the program over std's unit, which an edit of it leaves as it is.
#[test]
fn a_package_being_edited_is_checked_with_the_program_over_std_s_unit() {
    let stored = How::Units {
        packages: "1",
        make: false,
    };
    let std_alone = How::Units {
        packages: "0",
        make: true,
    };
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let first = same(dir, std_alone);
    assert_eq!((first.ok, first.loaded), (true, 0), "{}", first.said);
    let made = units(dir);
    assert_eq!(made.len(), 1, "{made:?}");

    write(dir, "a", "n + 2", APP);
    let edited = same(dir, stored);
    assert_eq!(edited.loaded, 1, "{}", edited.said);
    assert_eq!(edited.out, "a3 2 13\n");
    // An error in it is reported as in a whole check.
    write(dir, "a", "n.nothing", APP);
    let refused = same(dir, stored);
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
    // (That a call through `any` may throw is a rule: the packages were checked with it.)
    ("anyf", None),
    ("del", Some("it deletes a property")),
    ("ext", None),
    ("freeze", Some("it freezes a type")),
    ("genthrow", None),
    ("getset", Some("it has a literal with accessors as data")),
    ("overrides", EXTENDS),
    // (Its trap writes any key, so the object it makes the package's `Conf` of is seen as one.)
    ("proxies", VIEWS),
    ("proxies_any", PROXIES),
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

#[test]
fn what_a_program_changes_for_a_package_is_as_in_a_whole_check() {
    check_programs("kinds", PROGRAMS);
}

/// Packages that make functions of an `any`, or give a function a type with other parameters: what
/// that takes is known of the whole program, so they are never in std's unit.
#[test]
fn packages_that_convert_functions_are_checked_with_the_program() {
    refuse_programs("converts", &["functions", "iterables", "objects"]);
    refuse_programs("fnany", &["main"]);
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

/// What the unit's own passes use up or its passes over all of the program number: how a package
/// spells a union, which a message lists in the first spelling's order, and code for the
/// graphics card.
#[test]
fn what_a_package_s_check_numbers_and_spells_is_the_program_s() {
    let why = Some("one of them has functions for the graphics card");
    check_programs("unions", &[("inline", None), ("declared", None)]);
    check_programs("gpu", &[("two", why)]);
}

/// A type that JSON can't decode is an error also in a function of the package that nothing calls, and
/// where the program has no JSON of its own.
#[test]
fn a_mistake_in_a_package_s_unreached_code_is_told() {
    check_programs("mistakes", &[("json", None), ("plain", None)]);
}
