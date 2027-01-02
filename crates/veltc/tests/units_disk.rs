//! Which programs std's unit on disk serves (`VELT_UNITS=2` with `VELT_UNITS_DISK`, velt_sema
//! `units::disk`, #2943): a program that leaves std's check as it is keeps std's unit from its
//! check and loads it in the next one, also when it writes keys directly (`o[k] = v`) or declares
//! a class named as one of std's; and which of std's bodies a check that loads it checks again.

mod no_window;
mod test_dir;

/// `velt check` of `src` by units with std's unit kept in `disk`, `VELT_UNITS_DECODE_TRACE` set to
/// `trace` if given: whether it passed, and its stderr.
fn check_on_disk(disk: &std::path::Path, src: &str, trace: Option<&str>) -> (bool, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_DECODE_TRACE");
    if let Some(t) = trace {
        cmd.env("VELT_UNITS_DECODE_TRACE", t);
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

/// The units in `disk`.
fn units_in(disk: &std::path::Path) -> usize {
    (std::fs::read_dir(disk).into_iter().flatten().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "unit"))
        .count()
}

/// A program that writes an element by a variable index (a direct write of a key, which only
/// std's checks of `defineProperty` calls read, and std has none) and declares a class named as
/// std's regex `Parser` (a name std's overload rewrite never looks up) keeps std's unit, and the
/// next check loads it. Before, either refused the unit, so nearly every program checked std
/// again (todo-api through its packages' classes and index writes).
#[test]
fn a_program_with_index_writes_and_a_class_named_as_std_s_loads_std_s_unit() {
    let src = r#"
class Parser {
  n = 0;
  next(): number {
    this.n += 1;
    return this.n;
  }
}

function main() {
  const xs: number[] = [0, 0];
  const i = 1;
  xs[i] = new Parser().next();
  console.log(xs[1]);
}
"#;
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    assert!(!said.contains("not kept on disk"), "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
}

/// A program that does change std's check still says why it neither loads nor keeps std's unit.
#[test]
fn a_program_that_shapes_std_says_why_it_keeps_no_unit() {
    let src = "import type { Cookie } from \"velt/net/http\";\n\
               declare module \"velt/net/http\" {\n  interface Cookie { mine?: number; }\n}\n\
               function main() {\n  const c = { name: \"a\", value: \"b\", mine: 1 } as Cookie;\n  \
               console.log(c.mine);\n}\n";
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    let why = "std's unit not kept on disk: the program adds to an interface of the unit's";
    assert!(said.contains(why), "{said}");
    assert_eq!(units_in(&disk), 0, "{said}");
}

/// What a program defines for itself alone leaves std's unit as it is: a symbol brand, a property
/// `Object.defineProperty` adds, a global namespace and what it adds to a module of its own. Such a
/// program keeps the unit one without them keeps, and loads it.
#[test]
fn a_program_with_brands_and_namespaces_of_its_own_shares_std_s_unit() {
    let own = r#"import type { Extra } from "./extra";
declare module "./extra" {
  interface Extra { more: number }
}
declare global {
  namespace Shapes {
    interface Box { n: number }
  }
}
const CELL = Symbol("cell");
interface Cell { value: number }
const cell: Cell = { value: 1 };
Object.defineProperty(cell, CELL, { value: true });
const fn = function named(): number { return 1; };
Object.defineProperty(fn, "label", { value: "x" });
const b: Shapes.Box = { n: 1 };
const e: Extra = { less: 1, more: 2 };
console.log(CELL in cell, cell, { ...cell }, (fn as any).label, b.n, e.more + e.less);
"#;
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, "console.log(1);\n", None);
    assert!(ok, "{said}");
    std::fs::write(
        dir.path().join("extra.velt"),
        "export interface Extra { less: number }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.velt"), own).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", &disk)
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_MAKE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    let printed = String::from_utf8_lossy(&out.stdout);
    assert_eq!(printed, "true { value: 1 } { value: 1 } x 1 3\n", "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    assert!(!said.contains("whole-program"), "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
}

/// A program with overloads keeps std's unit, the one a program without keeps, and loads it:
/// std's own calls take std's signatures only, whatever the program's overloaded methods are
/// named. Before, it was refused, and every check of such a program checked all of std again.
#[test]
fn a_program_with_overloads_shares_std_s_unit() {
    let src = r#"
function f(x: number): number;
function f(x: string): string;
function f(x: number | string): number | string {
  return x;
}

class List {
  push(x: number): number;
  push(x: string): string;
  push(x: number | string): number | string {
    return x;
  }
  static from(x: number): List;
  static from(x: string): List;
  static from(x: number | string): List {
    return new List();
  }
}

class More extends List {
  override push(x: number): number;
  override push(x: string): string;
  override push(x: number | string): number | string {
    return x;
  }
}

function main() {
  const s: string = f("a");
  const n: number = new More().push(1) + [1, 2].push(3);
  console.log(s, n, List.from("x").push("y").length, Array.from([1]).length);
}
"#;
    let wrong = "function f(x: number): number;\nfunction f(x: string): string;\n\
                 function f(x: number | string): number | string {\n  return x;\n}\n\
                 console.log(f(true));\n";
    let unit = |disk: &std::path::Path| {
        let mut units = (std::fs::read_dir(disk).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "unit"));
        std::fs::read(units.next().expect("a unit")).unwrap()
    };
    let dir = test_dir::TestDir::new();
    let (disk, other) = (dir.path().join("units"), dir.path().join("other"));
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
    let (ok, said) = check_on_disk(&other, "console.log(1);\n", None);
    assert!(ok, "{said}");
    assert!(
        unit(&disk) == unit(&other),
        "another unit than a program without overloads"
    );
    let (ok, said) = check_on_disk(&other, src, None);
    assert!(ok, "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    let (ok, said) = check_on_disk(&other, wrong, None);
    assert!(
        !ok && said.contains("no overload of `f` matches this call"),
        "{said}"
    );
}

/// A check that loads std's unit from disk decodes only the std definitions the program has, not
/// all of them: the passes over every definition ask whether the program has a std one before
/// reading it (reading decodes it), those over every definition of a kind find std's in the
/// modules the program loads by the unit's summary, and std's definitions of the other modules
/// are absent from the program built (`hir::Def::Absent`). Before, a pass over every definition
/// read every definition of std's unit.
#[test]
fn a_check_from_std_s_unit_on_disk_decodes_only_the_std_code_the_program_has() {
    let src = "class Greeter {\n  name = \"world\";\n  greet(): string {\n    return `hello ${this.name}`;\n  }\n}\n\
               async function later(): Promise<number> {\n  return 1;\n}\n\
               async function main() {\n  console.log(new Greeter().greet(), await later());\n}\n";
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    let (ok, said) = check_on_disk(&disk, src, Some("count"));
    assert!(ok, "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    let (decoded, held) = decoded_of(&said);
    assert!(
        decoded * 8 < held * DECODED_AT_MOST_EIGHTHS,
        "{decoded} of {held} entries decoded: {said}"
    );
}

/// A build that loads std's unit from disk decodes only the std definitions the program has
/// either. More passes run for it than for a check: they take out the arms of union views that
/// lowering must not see, find the function around each closure of the program (here one whose
/// variable changes), look for the parameters that take a function where an object in a field is
/// written to, at the program's own types for the keys an `any` may have and the methods it may
/// read, and at the object types alike one whose keys have an order. Before, each read every
/// definition.
#[test]
fn a_build_from_std_s_unit_on_disk_decodes_only_the_std_code_the_program_has() {
    let src = r#"
type Point = { x: number; y: number };
type Line = { from: Point };
function box<T>(value: T): any {
  return value;
}
async function later(): Promise<number> {
  return 1;
}
async function main() {
  let n = 0;
  const steps: (() => void)[] = [() => {
    n++;
  }];
  for (const step of steps) {
    step();
  }
  const line: Line = { from: { y: 1, x: n } };
  line.from.x = 2;
  console.log(JSON.stringify(line), box(line.from)["x"], await later());
}
"#;
    let (decoded, held, said) = decoded_by_a_build(src);
    assert!(
        decoded * 100 < held * BUILD_DECODES_AT_MOST_PERCENT,
        "{decoded} of {held} entries decoded: {said}"
    );
}

/// What asks for the classes that write themselves as a primitive (a class instance in a template
/// literal and in `+`), where a copy of an object may go, whether the program gives an error a
/// `cause` and what its `Promise.any` may reject with reads no more of std's unit than the program
/// has: std's own part of the first and third is in the unit's summary. Before, each read every
/// definition.
#[test]
fn text_of_objects_copies_and_causes_read_only_the_std_code_the_program_has() {
    let src = r#"
class Shape {
  name = "s";
  toString(): string {
    return this.name;
  }
}
async function fails(n: number): Promise<number> {
  await null;
  throw new RangeError(`below ${n}`);
}
async function main() {
  const shape = new Shape();
  console.log(`${shape}`, shape + "!");
  try {
    console.log(await Promise.any([fails(1), fails(2)]));
  } catch (e) {
    console.log(e instanceof AggregateError ? e.errors.length : "other");
  }
}
"#;
    let (decoded, held, said) = decoded_by_a_build(src);
    assert!(
        decoded * 100 < held * BUILD_DECODES_AT_MOST_PERCENT,
        "{decoded} of {held} entries decoded: {said}"
    );
}

/// How many entries of std's unit, kept on disk, the second build of `src` decodes, how many there
/// are, and what the build said.
fn decoded_by_a_build(src: &str) -> (usize, usize, String) {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let build = || {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "main.velt", "--emit", "vir"])
            .current_dir(dir.path())
            .env("VELT_BUILD_CACHE", dir.path().join("cache"))
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", &disk)
            .env("VELT_UNITS_DECODE_TRACE", "count")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        assert!(said.contains("std's unit loaded from disk"), "{said}");
        said
    };
    // The first writes the JSON code, for which the generator is told of the types there are.
    build();
    let said = build();
    let (decoded, held) = decoded_of(&said);
    (decoded, held, said)
}

/// The bound for the test above: the program decodes 21.5% (18,346 of 85,354), and 35% or more
/// with one of those passes reading every definition's record again.
const BUILD_DECODES_AT_MOST_PERCENT: usize = 28;

/// A program that views, casts or proxies objects held as `any` asks about the object literals, the
/// interfaces and the writes it has, not all of std's: each of these read every definition, in every
/// round of the check.
#[test]
fn a_program_with_dynamic_objects_reads_no_more_of_std_than_it_has() {
    for (name, src) in [
        (
            "void_field_any_read",
            "type Named<R> = { name: string } & { ref: R };\n\
             function make<R = void>(name: string): Named<R> { return { name, ref: null as any }; }\n\
             const a: any = make(\"card\");\n\
             console.log(a.name);\n",
        ),
        (
            "record_shaped_in_keyed",
            include_str!("../../../tests/golden/lang/record_shaped_in_keyed.velt"),
        ),
    ] {
        let (decoded, held, said) = decoded_by_a_build(src);
        assert!(
            decoded * 100 <= held * DYNAMIC_DECODES_AT_MOST_PERCENT,
            "{name}: {decoded} of {held}\n{said}"
        );
    }
}

/// The bound for the test above: the programs decode 13% and 10%, and 25% or more with one of those
/// passes reading every definition.
const DYNAMIC_DECODES_AT_MOST_PERCENT: usize = 18;

/// How many of the entries std's unit holds a check decoded, and how many there are, as
/// `VELT_UNITS_DECODE_TRACE=count` says.
fn decoded_of(said: &str) -> (usize, usize) {
    (said.lines())
        .find_map(|l| l.strip_prefix("velt-decode: total "))
        .and_then(|l| l.split_once(" of "))
        .and_then(|(n, of)| Some((n.trim().parse().ok()?, of.trim().parse().ok()?)))
        .unwrap_or_else(|| panic!("no decode count: {said}"))
}

/// What a program does with a lock, a task and a class test reads no more of std's unit than the
/// program has either: the checks of `with`'s callbacks and of what crosses to another task look
/// through the functions and closures the program has, `instanceof` and an object's key order
/// through the classes, told by the unit's summary. Before, each read every definition.
#[test]
fn the_checks_of_locks_tasks_and_classes_read_only_the_std_code_the_program_has() {
    let shapes = "interface Sized {\n  size(): number;\n}\nclass Shape {\n  name = \"s\";\n}\n\
                  class Square extends Shape implements Sized {\n  side = 2;\n  size(): number {\n    return this.side;\n  }\n}\n\
                  async function later(n: number): Promise<number> {\n  return n;\n}\n\
                  function big(x: Sized): boolean {\n  return LOOK;\n}\n\
                  async function main() {\n  const t = new Mutex([1]);\n  LOCK\n  \
                  console.log(big(new Square()), await later(2));\n}\n";
    let plain = shapes
        .replace("LOOK", "x.size() > 1")
        .replace("LOCK", "console.log(typeof t);");
    let looks = shapes.replace("LOOK", "x instanceof Shape").replace(
        "LOCK",
        "t.with((v) => {\n    v.push(1);\n  });\n  const f = () => t.with((v) => v.length);\n  spawn(async () => console.log(f()));",
    );
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, &plain, None);
    assert!(ok, "{said}");
    let read = |src: &str| {
        let (ok, said) = check_on_disk(&disk, src, Some("count"));
        assert!(ok && said.contains("std's unit loaded from disk"), "{said}");
        decoded_of(&said).0
    };
    let (plain, looks) = (read(&plain), read(&looks));
    assert!(
        looks < plain + MORE_FOR_THE_CHECKS,
        "{looks} entries decoded, {plain} without the lock, the closure and the class test"
    );
}

/// The bound for the test above: the programs decode 13% and 10%, and 25% or more with one of those
/// passes reading every definition.
const MORE_FOR_THE_CHECKS: usize = 3_000;

/// The bound for the first test above, in eighths of the entries the unit's tables hold: this program
/// decodes 58.5% of them (32,374 of 55,341), mostly the prelude's and the executor's definitions
/// and their implementations; with every pass reading every definition again it decodes 67.4%
/// (37,280; bodies the program doesn't have stay unread either way).
const DECODED_AT_MOST_EIGHTHS: usize = 5;

/// std's unit is kept under a key of std's files by the hashes of their contents: those std's
/// snapshot keeps for the files it serves, a file read from disk hashed the same way. So a check
/// that reads std from disk (the build cache's snapshot empty, filled as it ends) and the next,
/// which takes std from the snapshot, give the same key, and the next loads the unit the first
/// kept.
#[test]
fn std_s_unit_is_found_whether_std_comes_from_its_snapshot_or_from_disk() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), "console.log(\"hi\");\n").unwrap();
    let (disk, cache) = (dir.path().join("units"), dir.path().join("cache"));
    let check = || {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["check", "main.velt"])
            .current_dir(dir.path())
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", &disk)
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_BUILD_CACHE", &cache)
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_UNITS_DECODE_TRACE")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        said
    };
    let first = check();
    assert!(!first.contains("std's unit loaded from disk"), "{first}");
    assert_eq!(units_in(&disk), 1, "{first}");
    let second = check();
    assert!(second.contains("std's unit loaded from disk"), "{second}");
    assert_eq!(units_in(&disk), 1, "{second}");
}

/// `velt check` of a hello program for `target` (this machine when `None`) by units with std's
/// unit kept in `disk`: its stderr.
fn check_hello(disk: &std::path::Path, target: Option<&str>) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), "console.log(\"hi\");\n").unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_DECODE_TRACE");
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{target:?}: {said}");
    said
}

/// Each target has a unit of its own, with the std modules it uses: a check for one leaves the
/// other's kept, and both are served from then on, one after the other.
#[test]
fn each_target_keeps_std_s_unit_of_its_own() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let targets = ["wasm32-wasip1", "x86_64-unknown-linux-gnu"];
    for t in targets {
        let said = check_hello(&disk, Some(t));
        assert!(!said.contains("from disk"), "{t} has no unit yet:\n{said}");
    }
    assert_eq!(units_in(&disk), targets.len());
    for t in targets {
        let said = check_hello(&disk, Some(t));
        assert!(said.contains("std's unit loaded from disk"), "{t}:\n{said}");
    }
}

/// The facts of std kept beside its unit, lost or damaged, are written again by the next check,
/// which loads all of std for want of them.
#[test]
fn lost_or_damaged_facts_are_written_again() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    check_hello(&disk, None);
    let facts = (std::fs::read_dir(&disk).unwrap().flatten())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "facts"))
        .expect("the facts are kept");
    let whole = std::fs::read(&facts).unwrap();
    std::fs::remove_file(&facts).unwrap();
    let said = check_hello(&disk, None);
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    assert!(
        std::fs::read(&facts).ok().as_ref() == Some(&whole),
        "lost facts were not written again"
    );
    std::fs::write(&facts, &whole[..whole.len() / 2]).unwrap();
    check_hello(&disk, None);
    assert!(
        std::fs::read(&facts).unwrap() == whole,
        "damaged facts were not written again"
    );
}

/// A check from std's unit on disk reads std's modules as the skeletons std's snapshot keeps
/// (velt_loader `std_skeleton`), and says what a check of std's files says: the raw names only
/// trusted packages may import are refused, and an interface that extends std's function type is
/// a function too.
#[test]
fn what_a_check_reads_of_std_s_syntax_it_reads_of_the_skeletons() {
    let raw = "import { CFunction, errno, Ptr } from \"velt/ffi\";
import * as ffi from \"velt/ffi\";
console.log(1);
";
    let names = "interface Listener extends EventListener { tag: string; }
                 const heard: EventListener = (e) => { console.log(e.type); };
                 function tagged(l: Listener, e: Event): void { console.log(l.tag); l(e); }
                 const t = new EventTarget();
                 t.addEventListener(\"x\", heard);
                 t.dispatchEvent(new Event(\"x\"));
                 heard(1);
";
    let dir = test_dir::TestDir::new();
    let (disk, cache) = (dir.path().join("units"), dir.path().join("cache"));
    let check = |src: &str, units: bool| {
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["check", "main.velt"])
            .current_dir(dir.path())
            .env("VELT_BUILD_CACHE", &cache)
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_UNITS_DECODE_TRACE");
        match units {
            true => cmd
                .env("VELT_UNITS", "2")
                .env("VELT_UNITS_DISK", &disk)
                .env("VELT_UNITS_MAKE", "1"),
            false => cmd.env("VELT_UNITS", "off"),
        };
        let said = String::from_utf8_lossy(&cmd.output().unwrap().stderr).into_owned();
        let loaded = said.contains("std's unit loaded from disk");
        let said = (said.lines()).filter(|l| !l.starts_with("velt-units:"));
        (loaded, said.collect::<Vec<_>>().join("\n"))
    };
    // The snapshot and std's unit.
    check("console.log(1);\n", true);
    for src in [raw, names] {
        let (loaded, by_units) = check(src, true);
        assert!(loaded, "std's unit was not loaded: {by_units}");
        assert_eq!(by_units, check(src, false).1);
    }
    let said = check(raw, true).1;
    for name in ["CFunction", "errno", "Ptr"] {
        assert!(
            said.contains(&format!("`{name}`")),
            "{name} was let through: {said}"
        );
    }
}

/// A check by units of a hello program in `dir`, std's unit kept in `dir/units`, with the build
/// cache `cache` (a directory or `off`): how many std files the key of std's sources read and
/// hashed, and what the check printed.
fn key_reads(dir: &std::path::Path, cache: &std::ffi::OsStr) -> (usize, String) {
    std::fs::write(dir.join("main.velt"), "console.log(\"hi\");\n").unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_KEY_TRACE", "1")
        .env("VELT_BUILD_CACHE", cache)
        .env_remove("VELT_UNITS_FREEZE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    let read = (said.lines())
        .find_map(|l| {
            l.strip_prefix("velt-units: key read ")?
                .strip_suffix(" std files")
        })
        .and_then(|n| n.parse::<usize>().ok());
    (
        read.unwrap_or_else(|| panic!("no key read count:\n{said}")),
        said,
    )
}

/// The key of std's sources hashes std's files once: those std's snapshot doesn't hold (most of
/// std for a hello program) are kept beside std's unit by size and time (`std-file-hashes`), and
/// the next check reads none of them. Before, every check read and hashed them again.
#[test]
fn the_key_of_std_s_sources_reads_std_s_files_once() {
    let dir = test_dir::TestDir::new();
    let cache = dir.path().join("cache");
    let (first, said) = key_reads(dir.path(), cache.as_os_str());
    assert!(first > 100, "{said}");
    let (again, said) = key_reads(dir.path(), cache.as_os_str());
    assert_eq!(again, 0, "{said}");
}

/// With the build cache off, the key reads and hashes every std file each time and keeps no
/// memo: std's snapshot is off then too, and an edit that keeps a file's size and modification
/// time must not be missed.
#[test]
fn with_the_build_cache_off_the_key_reads_every_std_file_each_time() {
    let dir = test_dir::TestDir::new();
    let off = std::ffi::OsStr::new("off");
    let (first, said) = key_reads(dir.path(), off);
    assert!(first > 100, "{said}");
    let (again, said) = key_reads(dir.path(), off);
    assert_eq!(again, first, "{said}");
    assert!(!dir.path().join("units/std-file-hashes").exists());
}

/// `velt check` of `src` by units with std's unit kept in `disk` (made by the first check), and
/// the std bodies the app's check checked again (`VELT_UNITS_GLUE_TRACE`): whether it passed,
/// whether std's unit came from disk, and those bodies' names.
fn glue_checked_again(disk: &std::path::Path, src: &str) -> (bool, bool, Vec<String>) {
    glue_again_in("check", disk, src)
}

/// [`glue_checked_again`] of `velt check` or `velt build`.
fn glue_again_in(command: &str, disk: &std::path::Path, src: &str) -> (bool, bool, Vec<String>) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args([command, "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_GLUE_TRACE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let again = (said.lines())
        .filter_map(|l| l.strip_prefix("velt-units: glue checked again: "))
        .map(str::to_string)
        .collect();
    let loaded = said.contains("std's unit loaded from disk");
    (out.status.success(), loaded, again)
}

/// std's unit has the bodies that ask whether the program has `Proxy` as a program without it
/// does, as most are: a hello program checks none of std's bodies again. One that makes a proxy
/// checks those of them its code reaches again, where std's stage answered otherwise. Before,
/// std's unit had them as a program with `Proxy` does, and a hello program checked 129 bodies
/// again (todo-api over 6,000 times).
#[test]
fn a_program_without_proxy_checks_none_of_std_s_proxy_bodies_again() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let hello = "console.log(\"hi\");\n";
    let (ok, _, _) = glue_checked_again(&disk, hello);
    assert!(ok);
    let (ok, loaded, again) = glue_checked_again(&disk, hello);
    assert!(ok && loaded, "std's unit was not loaded");
    assert!(again.is_empty(), "checked again: {again:?}");
    let proxy = r#"
const p: any = new Proxy({ a: 1 } as any, {});
console.log(p.a);
console.log("a" in p);
"#;
    let (ok, loaded, again) = glue_checked_again(&disk, proxy);
    assert!(ok && loaded, "std's unit was not loaded");
    assert!(!again.is_empty(), "nothing checked again");
}

/// Types made after std's unit was read back have the one error type as those in it (#7066): a
/// function that throws is a `() => number`; and what throws an `Error` isn't taken for a call of a
/// proxy's trap, whose type has that error too: lowering would find that `f` throws nothing, and
/// the program would be built whole.
#[test]
fn a_function_that_throws_is_built_by_units() {
    let src = r#"
const f = (n: number): number => {
  if (n > 2) {
    throw new Error("no");
  }
  return n;
};
function half(n: number): number {
  if (n % 2 != 0) {
    throw new Error("odd");
  }
  return n / 2;
}
const g: () => number = () => f(1);
const all: (() => Promise<number>)[] = [async () => half(4)];
console.log(g(), await all[0]());
"#;
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check_on_disk(&disk, src, None);
    assert!(ok, "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", &disk)
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1 2\n", "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    assert!(!said.contains("whole-program"), "{said}");
    assert!(!said.contains("can't serve"), "{said}");
}

/// A build of a program that calls methods of an `any` has std's for one, whose calls of the
/// program's functions throw what those do. Checking them brings in more of std's modules, which
/// changes only the bodies with a dispatch over classes: the others are checked once. Before, they were
/// once for each time modules came in, twice here and three times with `readFile`.
#[test]
fn std_s_methods_of_an_any_are_checked_once_for_a_program() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let src = r#"import { readFile } from "velt/fs";
const v: any = [await readFile("main.velt")];
console.log(v.map((x: any) => x), v.filter((x: any) => x !== 1), v.join("-"));
console.log(v[0].split("a"), v[0].replace("a", "b"));
"#;
    let (ok, _, _) = glue_again_in("build", &disk, src);
    assert!(ok);
    let (ok, loaded, again) = glue_again_in("build", &disk, src);
    assert!(ok && loaded, "std's unit was not loaded");
    let times = |name: &str| again.iter().filter(|n| *n == name).count();
    let of_any = |n: &&String| {
        n.contains("any_array_methods::anyArr_") || n.contains("any_string_patterns::anyStr_")
    };
    let methods: Vec<&String> = again.iter().filter(of_any).collect();
    assert!(methods.len() > 5, "{again:?}");
    for m in methods {
        assert_eq!(times(m), 1, "{m}: {again:?}");
    }
    // The text of an `any`, by its class.
    assert!(
        times("std/lang/hooks/any_text::anyText") > 1,
        "a dispatch was not checked again for the modules that came in: {again:?}"
    );
}

/// A syntax error in a program whose check would go by std's unit: loaded again for a whole check,
/// it is reported once. Before, the check chose the unit again each time and never ended.
#[test]
fn a_syntax_error_ends_a_check_by_the_unit() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, _, _) = glue_checked_again(&disk, "console.log(\"hi\");\n");
    assert!(ok);
    let src = "async function f() {\n  const m = await import(\"./x.velt\");\n}\nf();\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut check = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "always")
        .env("VELT_UNITS_DISK", &disk)
        .env("VELT_BUILD_CACHE", "off")
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while check.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > until {
            check.kill().unwrap();
            check.wait().unwrap();
            panic!("the check doesn't end");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let out = check.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert_eq!(said.matches("dynamic `import()`").count(), 1, "{said}");
}

/// A check says which it is: no unit is on disk for it, or the one there doesn't load.
#[test]
fn a_check_the_unit_does_not_serve_says_why() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let hello = "console.log(1);\n";
    let (ok, said) = check_on_disk(&disk, hello, None);
    assert!(ok, "{said}");
    let units = || {
        (std::fs::read_dir(&disk).unwrap().flatten())
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "unit"))
            .expect("a unit")
    };
    // The unit is made again after each.
    std::fs::write(units(), "no unit").unwrap();
    let (ok, said) = check_on_disk(&disk, hello, None);
    assert!(ok, "{said}");
    let why = "std's unit can't serve this check: ";
    let damaged = format!("{why}std's unit on disk does not load");
    assert!(said.contains(&damaged), "{said}");
    std::fs::remove_file(units()).unwrap();
    let (ok, said) = check_on_disk(&disk, hello, None);
    assert!(ok, "{said}");
    let none = format!("{why}std's unit for this check is not on disk");
    assert!(said.contains(&none), "{said}");
    let (ok, said) = check_on_disk(&disk, hello, None);
    assert!(ok && !said.contains(why), "{said}");
}
