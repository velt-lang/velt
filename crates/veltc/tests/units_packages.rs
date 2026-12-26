//! The packages of a program checked with std in one unit, before the program
//! (`VELT_UNITS_PACKAGES=1`, velt_sema `units::at::packages`, #7066 part B): the program prints
//! and reports what a whole-program build of it does, and the unit kept on disk serves an edit of
//! the program and no edit of a package or of what the program changes in one.

mod no_window;
mod test_dir;

use std::path::Path;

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

export function total(shapes: Shape[]): number {
  let sum = 0;
  for (const s of shapes) {
    s.grow(1);
    sum += s.area();
  }
  return sum;
}
"#;

const APP: &str = r#"import { counter, named, Shape, total } from "lib";

class Square implements Shape {
  constructor(private side: number) {}
  area(): number {
    return this.side * this.side;
  }
  grow(by: number) {
    this.side += by;
  }
}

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

struct Ran {
    out: String,
    /// What it says besides the `velt-units:` lines.
    err: String,
    loaded: bool,
    ok: bool,
    said: String,
}

/// `velt run` of the program, whole or with its packages in std's unit.
fn run(dir: &Path, by_units: bool) -> Ran {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"])
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_UNITS")
        .env_remove("VELT_UNITS_DECODE_TRACE")
        // A write to the finished unit fails the build instead of being counted.
        .env("VELT_UNITS_FREEZE", "panic");
    if by_units {
        cmd.env("VELT_UNITS", "2")
            .env("VELT_UNITS_PACKAGES", "1")
            .env("VELT_UNITS_DISK", dir.join("units"))
            .env("VELT_UNITS_MAKE", "1");
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let err = said.lines().filter(|l| !l.starts_with("velt-units:"));
    Ran {
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: err.collect::<Vec<_>>().join("\n"),
        loaded: said.contains("std's unit loaded from disk"),
        ok: out.status.success(),
        said,
    }
}

/// Runs the program both ways: the same output and errors. Gives the run by units.
fn same(dir: &Path) -> Ran {
    let whole = run(dir, false);
    let units = run(dir, true);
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

/// Fields without a written type whose types are a package's, of the unit, and the program's own:
/// both are found again by name in the next round.
#[test]
fn an_inferred_field_has_a_type_of_a_package_or_of_the_program() {
    let app = APP.replace("import { ", "import { Box, ").replace(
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
class Table {
  box = boxed(4);
  own = square(5);
  all = shapes();
}
const t = new Table();
console.log(t.box.n, t.own.area(), total(t.all));

// Never called"#,
    );
    let dir = test_dir::TestDir::new();
    write(dir.path(), "a", "n + 1", &app);
    for loaded in [false, true] {
        let ran = same(dir.path());
        assert!(ran.ok && ran.loaded == loaded, "{}", ran.said);
        assert_eq!(ran.out, "4 25 16\na2 2 13\n");
    }
}

#[test]
fn the_unit_with_the_packages_serves_edits_of_the_program_alone() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n + 1", APP);
    let first = same(dir);
    assert!(first.ok && !first.loaded, "{}", first.said);
    assert_eq!(first.out, "a2 2 13\n");

    // The program's edit: the unit serves it.
    write(
        dir,
        "a",
        "n + 1",
        &APP.replace("new Square(2)", "new Square(3)"),
    );
    let edited = same(dir);
    assert!(edited.loaded, "{}", edited.said);
    assert_eq!(edited.out, "a2 2 20\n");

    // An edit of the package, and one of the constant the program defines in it.
    write(dir, "a", "n + 2", APP);
    let package = same(dir);
    assert!(!package.loaded, "{}", package.said);
    assert_eq!(package.out, "a3 2 13\n");
    write(dir, "b", "n + 2", APP);
    let defined = same(dir);
    assert!(!defined.loaded, "{}", defined.said);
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
    let refused = same(dir);
    assert!(!refused.ok, "{}", refused.out);
    let message = "this async closure modifies captured `box`, so it must stay on the task";
    assert!(refused.err.contains(message), "{}", refused.err);
    // From the unit on disk too.
    let again = same(dir);
    assert!(
        again.loaded && again.err.contains(message),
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
    let first = same(dir);
    assert_eq!(first.out, "a2 8\n", "{}", first.said);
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

/// Programs over [`BASE`], and what they print, as Node does.
const SUBCLASSES: [(&str, &str); 4] = [
    (
        "class E extends D {\n  valueOf(): number {\n    return this.n;\n  }\n}\n\
         console.log(concat(new E(4)), concat(new D(1)));\n",
        "4 [object Object]\n",
    ),
    (
        "class E extends D {\n  [Symbol.toPrimitive](hint: string): string {\n    return hint + this.n;\n  }\n}\n\
         console.log(concat(new E(4)), shown(new E(5)), all<D>([new E(6)]));\n",
        "default4 string5 string6\n",
    ),
    (
        "class E extends D {\n  toJSON(): number {\n    if (this.n > 1) {\n      throw new RangeError(\"n\");\n    }\n    return 7;\n  }\n}\n\
         console.log(json([new E(1)]), json([new E(2)]));\n",
        "[7] caught RangeError: n\n",
    ),
    (
        "const p = new Proxy(new D(1), {\n  get(t: any, k: any): any {\n    throw new RangeError(\"g\");\n  },\n}) as D;\n\
         console.log(read(p), read(new D(2)));\n",
        "caught RangeError: g read 2\n",
    ),
];

#[test]
fn a_package_s_bodies_know_the_methods_the_program_s_subclasses_declare() {
    let mut wrong = String::new();
    for (app, prints) in SUBCLASSES {
        let dir = test_dir::TestDir::new();
        let app = format!("import {{ all, concat, D, json, read, shown }} from \"lib\";\n{app}");
        write(dir.path(), "a", "n", &app);
        std::fs::write(dir.path().join("lib/src/lib.velt"), BASE).unwrap();
        for by_units in [false, true] {
            let ran = run(dir.path(), by_units);
            if ran.out != prints || ran.said.contains("whole-program") {
                wrong += &format!("by units {by_units}: {app}\n{}\n{}\n", ran.out, ran.said);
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
    // The unit is made for a program that freezes nothing, and serves the one that does.
    let free = same(dir.path());
    assert_eq!(
        free.out,
        "done 3\ndone 9\ndone 9\ndone 4\ndone 5\ndone 6\ndone 7\ndone 8\n"
    );
    std::fs::write(
        dir.path().join("app/main.velt"),
        app("Object.freeze(xs);\nObject.freeze(row);\n"),
    )
    .unwrap();
    let frozen = same(dir.path());
    let caught = "caught true 2\ncaught true 1\ncaught true 1\ncaught true 2\ncaught true 2\ncaught true 2\n\
                  caught true 1\ncaught true 1\n";
    assert_eq!(frozen.out, caught, "{}", frozen.said);
    assert!(frozen.loaded, "{}", frozen.said);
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
    let ran = same(dir.path());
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
