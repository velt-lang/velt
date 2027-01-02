//! A program whose packages are in a unit made over std's finished one (velt_sema `units::over`) does what it does
//! checked whole. The packages of the other tests of units go through it too, with `VELT_UNITS_OVER=force`; here
//! is what they don't tell: each test but the last fails without one thing that such a unit takes over or notes.

mod no_window;
mod test_dir;
mod units_packages_ways;

use std::path::Path;

use units_packages_ways::*;

/// Checks `app` whole and over a unit made and one loaded: `prints`, and its packages are in the unit.
fn over(dir: &Path, app: &str, prints: &str) {
    std::fs::write(dir.join("app/main.velt"), app).unwrap();
    for _ in ["made", "loaded"] {
        let ran = same(dir, How::Over);
        assert!(ran.ok && ran.loaded > 0, "{}", ran.said);
        assert_eq!(left_out(&ran), Vec::<&str>::new(), "{}", ran.said);
        assert_eq!(ran.out, prints, "{}", ran.said);
    }
}

/// None of the packages is the program's root: the top-level statements of each run, once, in the order of the
/// imports.
#[test]
fn the_top_level_statements_of_every_package_run() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let says = |name: &str| {
        format!("console.log(\"{name} starts\");\n\nexport const {name} = \"{name}\";\n")
    };
    for name in ["one", "two"] {
        let at = dir.join(name);
        std::fs::create_dir_all(at.join("src")).unwrap();
        std::fs::write(at.join("src/lib.velt"), says(name)).unwrap();
        let manifest = format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\" }};\n");
        std::fs::write(at.join("package.velt"), manifest).unwrap();
    }
    let app = "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"app\", version: \"0.1.0\", dependencies: { one: { path: \"../one\" }, two: { path: \"../two\" } } };\n";
    std::fs::write(dir.join("app/package.velt"), app).unwrap();
    for (first, second) in [("one", "two"), ("two", "one")] {
        let app = format!("import {{ {first} }} from \"{first}\";\nimport {{ {second} }} from \"{second}\";\n\nconsole.log({first}, {second});\n");
        let prints = format!("{first} starts\n{second} starts\n{first} {second}\n");
        over(dir, &app, &prints);
    }
}

/// What a constructor of std calls on `this` is known of std's unit alone, whose sources are left out
/// (`Summaries::ctor_calls`): a method of the program's class that it calls reads a field that has no value yet.
#[test]
fn what_std_s_constructors_call_is_taken_over() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let app = r#"import { named } from "lib";

class Noted extends Map<string, number> {
  seen: string[] = [];
  override set(k: string, v: number): this {
    console.log(k, this.seen === undefined);
    return super.set(k, v);
  }
}
new Noted([["a", 1]]).set("b", 2);
console.log(named());
"#;
    over(dir, app, "a true\nb false\na1\n");
}

/// A package's class changes itself where std's interface says nothing of it, which raises the interface's method
/// for all (`Summaries::declared_modes`): the program's own code is checked with the method as it is declared.
#[test]
fn a_method_of_std_s_that_a_package_raises_is_as_declared_for_the_program() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = r#"export class Asked implements ReadonlySetLike<number> {
  size: usize = 1;
  times = 0;
  has(value: number): boolean {
    this.times += 1;
    return value == 1;
  }
  keys(): Iterator<number> {
    return [1].values();
  }
}
"#;
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let app = r#"import { Asked } from "lib";

async function main() {
  const mine: ReadonlySetLike<number> = new Set([1, 2]);
  await spawn((async () => {
    console.log(mine.has(2), mine.has(3));
  })());
  const asked = new Asked();
  console.log(asked.has(1), new Set([1, 5]).isSupersetOf(asked), asked.times);
}
"#;
    over(dir, app, "true false\ntrue true 1\n");
}

/// What a package's method changes is found once its bodies are checked, and kept beside how it is declared
/// (`units::modes::declared_over`): the program's bodies are checked with the second, as in a whole check.
#[test]
fn a_package_s_methods_are_as_declared_for_the_program() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = "export class Counter {\n  n = 0;\n  bump(): number {\n    this.n += 1;\n    return this.n;\n  }\n}\n";
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let app = r#"import { Counter } from "lib";

async function main() {
  const c = new Counter();
  await spawn((async () => {
    console.log(c.bump());
  })());
}
"#;
    over(dir, app, "1\n");
}

/// A type that std has a name for is told by it (`Ctx::alias_names`).
#[test]
fn an_error_names_a_type_of_std_s_as_a_whole_check_does() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = "import { named } from \"lib\";\nimport { rmSync } from \"velt/fs\";\n\nrmSync(named(), 5);\n";
    write(dir, "a", "n", app);
    for _ in ["made", "loaded"] {
        let ran = same(dir, How::Over);
        assert!(!ran.ok && ran.err.contains("RmOptions"), "{}", ran.said);
    }
}

/// The package alone reads a member of an `any`, which the program's object has (`Summaries::member_readers`).
#[test]
fn a_member_that_only_a_package_reads_is_there() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = "export function label(o: any): string {\n  return `${o.label} ${o.twice(4)}`;\n}\n";
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let app = r#"import { label } from "lib";

class Tag {
  label = "tag";
  twice(n: number): number {
    return n * 2;
  }
}
console.log(label(new Tag()));
"#;
    over(dir, app, "tag 8\n");
}

/// The package makes an `any` of an object of its own, whose members the program reads (`Summaries::any_types`).
#[test]
fn an_object_that_a_package_makes_an_any_of_has_its_members() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = "class Hidden {\n  secret: number = 7;\n  inner: { deep: string } = { deep: \"d\" };\n}\n\nexport function make(): any {\n  return new Hidden();\n}\n";
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let app = "import { make } from \"lib\";\n\nconst o = make();\nconsole.log(o.secret, o.inner.deep, Object.keys(o).length);\n";
    over(dir, app, "7 d 2\n");
}

/// A write of the package's to an object that can't hold the value throws. A unit has every write that may be
/// one (`Views::untested`), as one made whole has, and none is one there: what tells is a cast to another type,
/// the program's (`put`, `tried`) or the package's own (`own`), and either has the package checked with the program.
#[test]
fn a_package_s_write_of_a_value_that_the_object_can_t_hold_throws() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = r#"export interface Wide {
  u: number | string;
}

export function put(w: Wide, v: number | string): void {
  w.u = v;
}

export function tried(w: Wide): string {
  try {
    w.u = "text";
    return "written";
  } catch (e) {
    return (e as Error).name;
  }
}

class Own {
  n = 1;
}

export function own(): string {
  const o = new Own();
  const held: any = o;
  try {
    (held as { n: number | string }).n = "text";
    return "written";
  } catch (e) {
    return `${(e as Error).name} ${o.n}`;
  }
}
"#;
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let owned = "import { own } from \"lib\";\n\nconsole.log(own());\n";
    let app = r#"import { own, put, tried, Wide } from "lib";

class Count {
  u = 1;
}
const c = new Count();
const held: any = c;
const w = held as Wide;
put(w, 2);
console.log(c.u, tried(w), own());
try {
  put(w, "text");
} catch (e) {
  console.log((e as Error).name, c.u);
}
"#;
    let programs = [
        (owned, "TypeError 1\n"),
        (app, "2 TypeError TypeError 1\nTypeError 2\n"),
    ];
    for (program, prints) in programs {
        std::fs::write(dir.join("app/main.velt"), program).unwrap();
        for _ in ["made", "loaded"] {
            let ran = same(dir, How::Over);
            assert_eq!(ran.out, prints, "{}", ran.said);
            let why = left_out(&ran);
            assert!(
                why.concat().ends_with("sees objects as other types"),
                "{}",
                ran.said
            );
        }
    }
}

/// The package alone calls a property as a method (`Summaries::called`): the program stores a method there that
/// uses `this`, which is refused as in a whole check.
#[test]
fn a_property_that_only_a_package_calls_as_a_method_counts() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = r#"import { press } from "lib";

interface Named {
  name: string;
  hit(): string;
}
const named: Named = {
  name: "g",
  hit(): string {
    return this.name;
  },
};
const { hit } = named;
const kept = named.hit;
console.log(press({ fire: kept }), typeof hit);
"#;
    write(dir, "a", "n", app);
    let lib = "export type Button = { fire: () => string };\n\nexport function press(b: Button): string {\n  return b.fire();\n}\n";
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    for _ in ["made", "loaded"] {
        let ran = same(dir, How::Over);
        assert!(!ran.ok && ran.err.contains("`fire`"), "{}", ran.said);
    }
}

/// The package alone calls std's methods that refuse an argument out of range: the variants that throw, which
/// no call names (`Lazy::asked_hooks`), are there for the program, whose `catch` takes the error.
#[test]
fn an_error_of_std_s_that_leaves_a_package_s_function_is_caught() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = r#"export function wide(s: string, n: number): string {
  return s.repeat(n);
}

export function filled(n: number): number {
  return new Array<number>(n).fill(0).length;
}

export function own(x: number, n: number): string {
  try {
    return x.toFixed(n);
  } catch (e) {
    return (e as Error).name;
  }
}

export function when(d: Date): string {
  return d.toISOString();
}
"#;
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let app = r#"import { filled, own, when, wide } from "lib";

function said(run: () => unknown): string {
  try {
    return String(run());
  } catch (e) {
    return `${(e as Error).name}: ${(e as Error).message}`;
  }
}
console.log(said(() => wide("ab", 2)), said(() => wide("ab", -1)));
console.log(said(() => filled(3)), said(() => filled(-3)));
console.log(own(1.5, 1), own(1.5, 101));
console.log(said(() => when(new Date(0))), said(() => when(new Date(NaN))));
"#;
    over(
        dir,
        app,
        "abab RangeError: Invalid count value: -1\n3 RangeError: Invalid array length\n1.5 RangeError\n1970-01-01T00:00:00.000Z RangeError: Invalid time value\n",
    );
}

/// A class whose objects a package alone disposes of while something else holds them, by a call and by a `using` whose
/// object something else has: what drops one last runs the hook no more, in the program's code too
/// (`hir::Program::disposed_explicitly`).
#[test]
fn what_a_package_disposes_of_is_not_disposed_of_again() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    let lib = r#"export class Door {
  times = 0;
  constructor(readonly name: string) {}
  [Symbol.dispose](): void {
    this.times += 1;
    console.log("closed", this.name, this.times);
  }
}
export class Gate extends Door {}
export class Hatch {
  constructor(readonly name: string) {}
  [Symbol.dispose](): void {
    console.log("shut", this.name);
  }
}
const kept: Gate[] = [];

export function close(d: Door): void {
  d[Symbol.dispose]();
}
function open(name: string): Gate {
  const g = new Gate(name);
  kept.push(g);
  return g;
}
export function visit(name: string): void {
  using g = open(name);
}
export function last(): Gate | undefined {
  return kept.pop();
}
"#;
    std::fs::write(dir.join("lib/src/lib.velt"), lib).unwrap();
    let app = r#"import { close, Door, Hatch, last, visit } from "lib";

class Own {
  [Symbol.dispose](): void {
    console.log("own");
  }
}
const held: Own[] = [];
function owned(): Own {
  const o = new Own();
  held.push(o);
  return o;
}
function rooms(): void {
  const d = new Door("front");
  close(d);
  console.log(d.name, d.times);
  visit("side");
  const g = last();
  console.log(g?.name, g?.times);
  using h = new Hatch("roof");
  using o = owned();
  console.log(h.name);
}
rooms();
console.log(held.length);
held.pop();
console.log("end");
"#;
    over(
        dir,
        app,
        "closed front 1\nfront 1\nclosed side 1\nside 1\nroof\nown\nshut roof\n1\nend\n",
    );
}

/// Without being told to, the process that makes the unit makes `http-server`'s so. Where this fails, a list of
/// the unit was added or a package's code fills another: see that a unit made over std's has all of it, by the
/// tests above and those with `VELT_UNITS_OVER=force`, and add it to velt_sema `units/over_lists.txt`. Until then
/// the unit is right, but takes twice as long.
#[test]
fn the_server_s_unit_is_made_so() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "console.log(1);\n");
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/http-server");
    let server = server.canonicalize().unwrap().display().to_string();
    let server = server.trim_start_matches(r"\\?\").replace('\\', "/");
    let app = format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"app\", version: \"0.1.0\", dependencies: {{ \"velt/net/http/server\": {{ path: \"{server}\" }} }} }};\n");
    std::fs::write(dir.join("app/package.velt"), app).unwrap();
    let units = dir.join("units");
    let velt = |args: &[&str]| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.join("app"))
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", &units)
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_UNITS_PACKAGES", "all")
            .env("VELT_UNITS_SAY", "1")
            .env_remove("VELT_UNITS_OVER")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        said
    };
    // Std's own, as a toolchain has it.
    velt(&["check", "main.velt"]);
    std::fs::create_dir_all(dir.join("made")).unwrap();
    let at = dir.join("made").display().to_string();
    let said = velt(&[
        "cache",
        "warm-package",
        ".",
        "velt/net/http/server",
        &at,
        "unit",
    ]);
    assert!(said.contains("made over std's unit"), "{said}");
    assert!(!said.contains("made whole"), "{said}");
}
