//! A debug build takes the functions earlier builds compiled (`VELT_KEPT_FUNCTIONS=1`,
//! crates/veltc/src/driver/kept_fns.rs), and is the program a build without them makes.

use std::path::Path;

mod no_window;
mod test_dir;

/// Builds `src` as `dir`'s program: what the compiler said.
fn build(dir: &Path, src: &str) -> String {
    let (file, exe) = (dir.join("main.velt"), dir.join("program.exe"));
    std::fs::write(&file, src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_KEPT_FUNCTIONS", "1")
        .env("VELT_KEPT_FROM_FIRST", "1")
        .env("VELT_LOWER_PROFILE", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    err
}

/// [`build`], and runs it: what it printed, how many functions were taken.
fn run(dir: &Path, src: &str) -> (String, usize) {
    let err = build(dir, src);
    let exe = dir.join("program.exe");
    let taken = err.lines().find_map(|l| {
        let (_, rest) = l.strip_prefix("velt: ")?.split_once(" functions: ")?;
        rest.split_once(" taken")?.0.parse().ok()
    });
    let ran = no_window::command(&exe).output().unwrap();
    let said = String::from_utf8_lossy(&ran.stderr);
    // An error the program ends with is what it does; a signal is not.
    let ended = ran.status.code().is_some_and(|c| c < 100);
    assert!(ended, "{:?} {said}", ran.status);
    let printed = String::from_utf8_lossy(&ran.stdout).into_owned();
    (printed, taken.expect("how many functions were taken"))
}

/// Builds `first`, then `second` twice: what each printed. The last build finds nearly all of it.
fn kept(first: (&str, &str), second: (&str, &str)) {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, first.0), (first.1.into(), 0));
    let (printed, taken) = run(dir, second.0);
    assert_eq!(printed, second.1);
    assert!(taken > 100, "{taken} taken after the edit");
    let (printed, again) = run(dir, second.0);
    assert_eq!(printed, second.1);
    assert!(again >= taken, "{again} taken of the same program");
}

/// An allocation of a size known when the program runs calls a wrapper that has std's hook inline:
/// the hook is needed whole.
#[test]
fn the_allocators_hooks_are_not_taken() {
    const SRC: &str = "function fill(n: number): number[] {
  const out: number[] = [];
  for (let i = 0; i < n; i++) { out.push(i * 2); }
  return out.map((x) => x + 1);
}
function main() { console.log(fill(5), `${fill(300).length}`); }
";
    let printed = "[ 1, 3, 5, 7, 9 ] 300\n";
    kept((SRC, printed), (SRC, printed));
}

/// A caller passes a function that isn't edited another number, too large for 32 bits.
#[test]
fn a_function_is_right_for_another_constant() {
    const SRC: &str = "function twice(n: number): number { return n * 2 + 1; }
function main() { console.log(twice(3), Math.max(4, 5)); }
";
    let edited = SRC.replace("twice(3)", "twice(10000000000)");
    kept((SRC, "7 5\n"), (&edited, "20000000001 5\n"));
}

/// Types, methods and subclasses change under functions that ask about them.
#[test]
fn an_edit_of_a_type_reaches_what_asked_about_it() {
    const SRC: &str = "class Shape {
  constructor(public w: number) {}
  area(): number { return this.w; }
}
function total(all: Shape[]): number { return all.reduce((s, x) => s + x.area(), 0); }
function main() { const s = new Shape(3); console.log(total([s, new Shape(4)]), s); }
";
    let field = SRC.replace("public w: number", "public w: number, public h: number = 2");
    kept(
        (SRC, "7 Shape { w: 3 }\n"),
        (&field, "7 Shape { w: 3, h: 2 }\n"),
    );
    let below = format!(
        "{}class Big extends Shape {{ override area(): number {{ return this.w * 10; }} }}\n",
        SRC.replace("new Shape(4)", "new Big(4)")
    );
    kept((SRC, "7 Shape { w: 3 }\n"), (&below, "43 Shape { w: 3 }\n"));
}

const ASYNC: &str = "class Job { constructor(public id: number) {} }
async function step(j: Job, by: number): Promise<number> {
  await sleep(1);
  return j.id * by;
}
async function run(all: Job[]): Promise<number> {
  let sum = 0;
  for (const j of all) { sum += await step(j, 2); }
  return sum;
}
async function main() { console.log(await run([new Job(1), new Job(2)])); }
";

/// The state of a kept `async` function is the one its poll function was compiled for.
#[test]
fn a_kept_async_function_has_its_state() {
    let src = ASYNC;
    kept((src, "6\n"), (src, "6\n"));
    // Its caller is another, it isn't.
    let caller = src.replace("sum += await", "sum += 1 + await");
    kept((src, "6\n"), (&caller, "8\n"));
    // What its state holds is laid out otherwise.
    let field = src.replace(
        "public id: number",
        "public name: string, public id: number",
    );
    let field = field.replace("new Job(", "new Job(\"job\", ");
    kept((src, "6\n"), (&field, "6\n"));
    // It awaits in a loop, with more to keep over it.
    let looped = src.replace(
        "  await sleep(1);\n",
        "  let n = 0;\n  for (const x of [1, 2, 3]) { await sleep(1); n += x; }\n  if (n !== 6) { return n; }\n",
    );
    kept((src, "6\n"), (&looped, "6\n"));
}

/// Two `async` functions that await each other: asking about one comes to the other and back.
#[test]
fn async_functions_that_await_each_other() {
    const SRC: &str = "async function even(n: number): Promise<boolean> {
  return n === 0 ? true : await odd(n - 1);
}
async function odd(n: number): Promise<boolean> {
  return n === 0 ? false : await even(n - 1);
}
async function main() { console.log(await even(10), await odd(4)); }
";
    kept((SRC, "true false\n"), (SRC, "true false\n"));
    let edited = SRC.replace("await odd(4)", "await odd(5), await even(3)");
    kept((SRC, "true false\n"), (&edited, "true true false\n"));
}

/// A pass that meets a type to count while it works an answer out records nothing from there on.
#[test]
fn recording_ends_inside_an_answer() {
    const SRC: &str = include_str!("../../../tests/golden/lang/proxy_throws.velt");
    const PRINTED: &str = include_str!("../../../tests/golden/lang/proxy_throws.out");
    kept((SRC, PRINTED), (SRC, PRINTED));
}

/// A function that several types share asks about places a type stands in, which have no name:
/// it is lowered every time, and the build goes on.
#[test]
fn a_shared_body_is_not_kept() {
    const SRC: &str = include_str!("../../../tests/golden/lang/any_literal_shared.velt");
    const PRINTED: &str = include_str!("../../../tests/golden/lang/any_literal_shared.out");
    kept((SRC, PRINTED), (SRC, PRINTED));
}

/// A function calls a table of the program's functions, which is built last: it is made again for
/// the kept caller.
#[test]
fn a_table_built_last_is_there_for_a_kept_caller() {
    const SRC: &str =
        include_str!("../../../tests/golden/lang/never_object_spread_after_any_write.velt");
    const PRINTED: &str =
        include_str!("../../../tests/golden/lang/never_object_spread_after_any_write.out");
    kept((SRC, PRINTED), (SRC, PRINTED));
}

/// That the program's own code does something is known of a kept function too: without it the build
/// after the next would start from no counted types, as for a program that does it no more.
#[test]
fn what_own_code_does_is_told_of_kept_functions() {
    const SRC: &str = "function put(o: any): void { o.x = 2; delete o.y; }
function show(n: number): number { return n + 1; }
function main() {
  const o: any = { x: 1, y: 3 };
  put(o);
  console.log(JSON.stringify(o), show(1));
}
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let first = run(dir, SRC);
    assert!(first.0.contains(" 2\n"), "{}", first.0);
    for n in 2..5 {
        let said = build(dir, &SRC.replace("n + 1", &format!("n + {n}")));
        assert!(!said.contains("starts from nothing"), "{said}");
    }
}

/// The drop of an `async` function's state and the program's entry know a poll function from the
/// answer that gives them its state: what only that function reaches stays in the program (here
/// the transfer of the error it rejects with, an entry of the class's table).
#[test]
fn what_an_answer_gives_is_reached() {
    const SRC: &str =
        include_str!("../../../tests/golden/std/promise_in_state_report_order_two.velt");
    let printed = "throwing k0\nthrowing spawned\nthrowing spawned\n";
    kept((SRC, printed), (SRC, printed));
}

/// Where the program doesn't have what a kept function calls (here: its version says it calls
/// another function), the build starts over without the store, says so, and the next one keeps
/// functions again.
#[test]
fn a_store_that_does_not_fit_is_built_without() {
    const SRC: &str = "function helper(n: number): number { return n + 1; }
function outer(n: number): number { let s = 0; for (let i = 0; i < n; i++) { s += helper(i); } return s; }
function main() { console.log(outer(4)); }
";
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    assert_eq!(run(dir, SRC).0, "10\n");
    let build = |env: &[(&str, &str)]| {
        let exe = dir.join("program.exe");
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("build")
            .arg(dir.join("main.velt"))
            .arg("-o")
            .arg(&exe)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_KEPT_FUNCTIONS", "1")
            .envs(env.iter().copied())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        let ran = no_window::command(&exe).output().unwrap();
        (String::from_utf8_lossy(&ran.stdout).into_owned(), said)
    };
    let spoilt = [("VELT_KEPT_SPOIL", "helper")];
    let (printed, said) = build(&spoilt);
    assert_eq!(printed, "10\n", "{said}");
    assert!(said.contains("built without the functions kept"), "{said}");
    let strict = [("VELT_KEPT_SPOIL", "helper"), ("VELT_KEPT_STRICT", "1")];
    // Its versions are gone: nothing is taken that could be spoilt.
    let (printed, said) = build(&strict);
    assert_eq!(printed, "10\n");
    assert!(!said.contains("kept"), "{said}");
}

/// A function that moved in its file says where it is now, and a place of another file it has (a
/// default argument's) says where that is, also when only that file changed.
#[test]
fn a_function_that_moved_says_where_it_is() {
    const MAIN: &str = "import { half, late } from \"./lib\";
function pick(at: number): number {
  const all = [1, 2, 3];
  return all.at(at)! + 1;
}
function inner(n: number): number {
  const f = (k: number): number => pick(k) + n;
  return f(n);
}
function reach(): number { return late() + 1; }
function main() {
  console.log(inner(1), half(1));
  console.log(LAST);
}
";
    const LIB: &str = "export function half(n: number): number { return n / 2; }
export function late(by: number = [4, 5].at(9)!): number { return by; }
";
    let above = |src: &str| format!("// One line more.\n{src}");
    for (last, place) in [("inner(9)", "main.velt:4:"), ("reach()", "lib.velt:2:")] {
        let main = MAIN.replace("LAST", last);
        let dirs = [test_dir::TestDir::new(), test_dir::TestDir::new()];
        let build = |n: usize, main: &str, lib: &str, kept: &str| {
            let dir = dirs[n].path();
            std::fs::write(dir.join("main.velt"), main).unwrap();
            std::fs::write(dir.join("lib.velt"), lib).unwrap();
            let exe = dir.join("program.exe");
            let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
                .current_dir(dir)
                .args(["build", "main.velt", "-o"])
                .arg(&exe)
                .env("VELT_BUILD_CACHE", dir.join("cache"))
                .env("VELT_BUILD_STAMP", "off")
                .env("VELT_KEPT_FUNCTIONS", kept)
                .env("VELT_KEPT_FROM_FIRST", "1")
                .env("VELT_KEPT_STRICT", "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{said}");
            let ran = no_window::command(&exe).output().unwrap();
            [ran.stdout, ran.stderr].map(|t| String::from_utf8_lossy(&t).into_owned())
        };
        let first = build(0, &main, LIB, "1");
        assert!(first.concat().contains(place), "{first:?}");
        for (main, lib) in [
            (above(&main), LIB.to_string()),
            (main.clone(), above(LIB)),
            (
                main.replace("function main()", "// Another.\nfunction main()"),
                above(&above(LIB)),
            ),
            (above(&above(&main)), LIB.to_string()),
        ] {
            let kept = build(0, &main, &lib, "1");
            assert_eq!(kept, build(1, &main, &lib, "0"));
        }
    }
}
function inner(n: number): number {
  const f = (k: number): number => pick(k) + n;
  return f(n);
}
function main() {
  for (const n of [1, 9]) {
    try { console.log(inner(n), half(n)); } catch (e) { console.log((e as Error).stack); }
  }
  try { console.log(reach()); } catch (e) { console.log((e as Error).stack); }
  console.log(pick(half(18)));
}
function reach(): number { return late() + 1; }
";
    const LIB: &str = "export function step(by: number = [4, 5].at(0)!): number { return by; }
export function late(by: number = [4, 5].at(9)!): number { return by; }
export function half(n: number): number {
  if (n === 7) { throw new Error(\"seven\"); }
  return n / 2;
}
";
    let dirs = [test_dir::TestDir::new(), test_dir::TestDir::new()];
    let build = |n: usize, main: &str, lib: &str, kept: &str| {
        let dir = dirs[n].path();
        std::fs::write(dir.join("main.velt"), main).unwrap();
        std::fs::write(dir.join("lib.velt"), lib).unwrap();
        let exe = dir.join("program.exe");
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .current_dir(dir)
            .args(["build", "main.velt", "-o"])
            .arg(&exe)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_KEPT_FUNCTIONS", kept)
            .env("VELT_KEPT_FROM_FIRST", "1")
            .env("VELT_KEPT_STRICT", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        let ran = no_window::command(&exe).output().unwrap();
        [ran.stdout, ran.stderr].map(|t| String::from_utf8_lossy(&t).into_owned())
    };
    let above = |src: &str| format!("// One line more.\n{src}");
    let between = MAIN.replace("function main()", "// Another.\nfunction main()");
    let first = build(0, MAIN, LIB, "1");
    // An element that isn't there, and a default argument's, whose place is in the other file.
    for place in ["main.velt:4:", "lib.velt:2:"] {
        assert!(first.concat().contains(place), "{first:?}");
    }
    let mut printed = vec![first];
    for (main, lib) in [
        (above(MAIN), LIB.to_string()),
        (MAIN.to_string(), above(LIB)),
        (between, above(&above(LIB))),
        (above(&above(MAIN)), LIB.to_string()),
    ] {
        let kept = build(0, &main, &lib, "1");
        assert_eq!(kept, build(1, &main, &lib, "0"));
        printed.push(kept);
    }
    assert_ne!(printed[0], printed[1]);
}
