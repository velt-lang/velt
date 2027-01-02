//! `velt build` and `velt run` by units (`VELT_UNITS=2`, `crates/veltc/src/driver/all_std.rs`):
//! the program built is the one a check by units checked, and a source generator's host (JSON) is
//! still built as one program. The nightly's `golden-units` runs every golden this way; these
//! guard the build path on pull requests, and a run with std and the program checked in one
//! context (`VELT_UNITS=1`) too.

mod no_window;
mod test_dir;

/// A JSON reader (built by the generator's host) beside an `extend` block and a std subclass.
const PROGRAM: &str = r#"
extend string {
  shout(): string {
    return this.toUpperCase() + "!";
  }
}

class AppError extends Error {
  constructor(m: string) {
    super(m);
    this.name = "AppError";
  }
}

type Point = { x: number; y: number };

function main() {
  const p = JSON.parse<Point>(`{"x":1,"y":2}`);
  console.log("hi".shout(), p.x + p.y, new AppError("e").name);
}
"#;

const PRINTS: &str = "HI! 3 AppError\n";

/// `velt <args>` in `dir` by units, with the checker's pass timings on stderr.
fn velt_by_units(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    velt_by_units_in(dir, "2", args)
}

/// `velt <args>` in `dir` by units in mode `mode` (`VELT_UNITS`), with the checker's pass timings
/// on stderr.
fn velt_by_units_in(dir: &std::path::Path, mode: &str, args: &[&str]) -> std::process::Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("VELT_UNITS", mode)
        .env("VELT_SEMA_TIMINGS", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .output()
        .unwrap()
}

/// The program's check started its app stage from std's frozen unit: the check was by units.
fn checked_by_units(stderr: &str) -> bool {
    stderr.contains("units: copy std")
}

#[test]
fn a_build_by_units_builds_the_program_its_check_by_units_checked() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let built = velt_by_units(dir.path(), &["build", "main.velt", "-o", "main"]);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert!(
        checked_by_units(&stderr),
        "the build didn't check by units:\n{stderr}"
    );
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let ran = no_window::command(exe).output().unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout), PRINTS);
}

/// `velt run` of a JSON program by units: its generator's host is built as one program (by units
/// it would need the generated code it is building, and fail).
#[test]
fn a_run_by_units_runs_a_json_program() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let ran = velt_by_units(dir.path(), &["run", "main.velt"]);
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{stderr}");
    assert!(
        checked_by_units(&stderr),
        "the run didn't check by units:\n{stderr}"
    );
    assert_eq!(String::from_utf8_lossy(&ran.stdout), PRINTS);
}

/// A build by units for Windows lowers no std code a Windows program can't link: it loads every
/// std file but the import map's unselected variants, and the POSIX-only signal hook
/// (`#sched-signal-hook`, whose `@export`ed handler calls C `write`) is one there. Checked
/// through the VIR, so it runs on any OS.
#[test]
fn a_build_by_units_for_windows_lowers_no_posix_only_std_code() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let args = [
        "build",
        "main.velt",
        "--target",
        "x86_64-pc-windows-msvc",
        "--emit",
        "vir",
    ];
    let built = velt_by_units(dir.path(), &args);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert!(checked_by_units(&stderr), "not checked by units:\n{stderr}");
    let vir = String::from_utf8_lossy(&built.stdout);
    for name in ["sched_signal", "sched__signal"] {
        assert!(
            !vir.contains(name),
            "the POSIX signal hook was lowered ({name})"
        );
    }
}

/// Numbers converted to text, alone and in a template.
const NUMBER_TEXT: &str = r#"
function main() {
  let n = 0;
  for (let i = 0; i < 9; i++) {
    const half = i / 2;
    n += half.toString().length + `${half}:${i}`.length;
  }
  console.log(n);
}
"#;

/// A program built by units has the functions of the one checked whole: std's inline printing
/// (velt_common `ON_DEMAND_FLOAT`) where it converts numbers to text, and nothing of it where it
/// converts none. Left out, each conversion calls `numberText` / `numberPush`, which prints the
/// same but slower.
#[test]
fn a_build_by_units_has_the_functions_of_one_checked_whole() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("text.velt"), NUMBER_TEXT).unwrap();
    let none = "console.log(\"a\" + \"b\");\n";
    std::fs::write(dir.path().join("none.velt"), none).unwrap();
    let functions = |file: &str, units: bool| {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["build", file, "--emit", "vir"])
            .current_dir(dir.path())
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_UNITS", "off");
        if units {
            cmd.env("VELT_UNITS", "2");
        }
        let built = cmd.output().unwrap();
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{file} {units}: {stderr}");
        // `fn#12 internal name(...) -> ... {`, whose numbers follow the definitions' order.
        let vir = String::from_utf8_lossy(&built.stdout).into_owned();
        let mut names: Vec<String> = (vir.lines())
            .filter_map(|l| l.strip_prefix("fn#")?.split_once(' '))
            .map(|(_, l)| l.split('(').next().unwrap().to_string())
            .collect();
        names.sort();
        names
    };
    for (file, inline) in [("text.velt", true), ("none.velt", false)] {
        let whole = functions(file, false);
        let has = whole.iter().any(|n| n.ends_with("floatText"));
        assert_eq!(has, inline, "{file}: {whole:?}");
        assert_eq!(functions(file, true), whole, "{file}");
    }
}

/// A panic under `catchPanic`, after an `await`.
const CATCH_PANIC: &str = r#"
import { catchPanic } from "velt/task";

async function boom(): Promise<number> {
  await yieldNow();
  panic("bomb");
  return 1;
}

async function main() {
  try {
    await catchPanic(() => boom());
    console.log("returned");
  } catch (e) {
    console.log("caught");
  }
}
"#;

/// A program that catches panics runs by units, in either mode, as it does checked whole: the
/// check demands std's panic path when the std code the program has calls `catchUnwind`, so its
/// calls get cleanup pads (velt_vir `cleanup.rs`). Without it the panic ended the process
/// (#3948). A program that doesn't catch gets no panic path, as checked whole. Generated code
/// catches on macOS and Linux only.
#[test]
fn a_run_by_units_catches_a_panic_under_catch_panic() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), CATCH_PANIC).unwrap();
    std::fs::write(dir.path().join("plain.velt"), PROGRAM).unwrap();
    for mode in ["1", "2"] {
        let built = velt_by_units_in(dir.path(), mode, &["build", "plain.velt", "--emit", "vir"]);
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{mode}: {stderr}");
        let vir = String::from_utf8_lossy(&built.stdout);
        assert!(
            !vir.contains("panicRaise"),
            "{mode}: std's panic path lowered"
        );
        if !cfg!(any(target_os = "macos", target_os = "linux")) {
            continue;
        }
        let ran = velt_by_units_in(dir.path(), mode, &["run", "main.velt"]);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{mode}: {stderr}");
        assert!(
            stderr.contains("units: app"),
            "{mode}: not by units:\n{stderr}"
        );
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "caught\n", "{mode}");
    }
}

/// A `get` trap throwing a string, read through std's proxy hooks: std's unit inferred the
/// hooks (and std's callers of them, `callArrayMethod` among them) with the traps' sets empty,
/// and a round of the app's stage solves the traps' variables from the program's traps again
/// (an earlier round's solution, `never`, kept would leave the hooks throwing nothing).
const PROXY_GET: &str = r#"
const p: any = new Proxy({ a: 1 }, {
  get(t, k, r) {
    if (k === "bad") {
      throw new Error("a string");
    }
    return Reflect.get(t, k, r);
  },
});
try {
  console.log(p.bad);
} catch (e) {
  console.log("caught", e.message);
}
"#;

/// A `set` and a `has` trap throwing classes: the program is checked again with the sets the
/// first check found, without variables, where std's trap variables stand for those sets.
const PROXY_TWO_TRAPS: &str = r#"
class E1 extends Error {}
class E2 extends Error {}

const s: any = new Proxy({ a: 1 } as any, {
  set(t, k, v, r) {
    if (k === "bad") {
      throw new E1("set");
    }
    return Reflect.set(t, k, v, r);
  },
});
const h: any = new Proxy({ a: 1 } as any, {
  has(t, k) {
    if (k === "bad") {
      throw new E2("has");
    }
    return Reflect.has(t, k);
  },
});

async function write(p: any, k: string): Promise<void> {
  p[k] = 1;
}

async function test(p: any, k: string): Promise<boolean> {
  return k in p;
}

async function run(): Promise<void> {
  await write(s, "bad").catch((e) => console.log("set", e instanceof E1, (e as Error).message));
  const r = await test(h, "bad").catch((e) => {
    console.log("has", e instanceof E2, (e as Error).message);
    return false;
  });
  console.log(r, await test(h, "a"));
}

run();
"#;

/// Programs whose proxy traps throw run by units as checked whole: std's proxy hooks and their
/// std callers throw what the program's traps throw (`throws::traps`).
#[test]
fn a_run_by_units_raises_std_s_proxy_hooks_to_what_the_traps_throw() {
    for (what, src, prints) in [
        ("get", PROXY_GET, "caught a string\n"),
        (
            "set and has",
            PROXY_TWO_TRAPS,
            "set true set\nhas true has\nfalse true\n",
        ),
    ] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = velt_by_units(dir.path(), &["run", "main.velt"]);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{what}: {stderr}");
        assert!(checked_by_units(&stderr), "{what}: not by units:\n{stderr}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), prints, "{what}");
    }
}

/// Overrides that throw where the base method doesn't: through the base type a call throws what
/// the overrides throw (their dispatch group's error type).
const OVERRIDES_THROW: &str = r#"
function boom(): number {
  throw new Error("boom");
}

class P {
  m(x: number = 1): number {
    return x;
  }
  get value(): number {
    return 1;
  }
  size(): number {
    return 1;
  }
}

class Q extends P {
  override m(x: number = boom()): number {
    return x;
  }
  override get value(): number {
    throw new Error("getter");
  }
  override size(): number {
    throw new Error("size");
  }
}

const ps: P[] = [new P(), new Q()];
for (const p of ps) {
  try {
    console.log(p.m());
  } catch (e) {
    console.log("caught", (e as Error).message);
  }
  try {
    console.log(p.value);
  } catch (e) {
    console.log("caught", (e as Error).message);
  }
  try {
    console.log(p.size());
  } catch (e) {
    console.log("caught", (e as Error).message);
  }
}
"#;

/// An abstract method returning `Promise<string>` rejects with what its `async` overrides throw:
/// a call through the base type settles with the overrides' result layout.
const OVERRIDES_REJECT: &str = r#"
class IoError extends Error {}

abstract class Source {
  abstract read(): Promise<number[]>;
  abstract text(): Promise<string>;
}

class Disk extends Source {
  fail: bool;
  constructor(fail: bool) {
    super();
    this.fail = fail;
  }
  async read(): Promise<number[]> {
    if (this.fail) {
      throw new IoError("read failed");
    }
    return [1, 2, 3];
  }
  async text(): Promise<string> {
    if (this.fail) {
      throw new IoError("text failed");
    }
    return "abc";
  }
}

async function show(s: Source, text: bool): Promise<void> {
  try {
    if (text) {
      console.log(await s.text());
    } else {
      console.log((await s.read()).length);
    }
  } catch (e) {
    console.log(`caught ${e instanceof IoError ? e.message : "another"}`);
  }
}

async function main() {
  await show(new Disk(false), true);
  await show(new Disk(true), true);
  await show(new Disk(true), false);
}
"#;

/// With std and the program checked in one context (`VELT_UNITS=1`), the program's overrides join
/// its dispatch groups: the memos std's bodies built over std's definitions alone are dropped
/// before the program is collected (#3887). Built from them, a call through the base type
/// reported "the error type here is not known yet", and an `async` override's promise was read
/// with the base method's layout (a crash).
#[test]
fn a_run_by_units_in_one_context_gives_the_program_s_overrides_their_groups() {
    for (what, src, prints) in [
        (
            "throws",
            OVERRIDES_THROW,
            "1\n1\n1\ncaught boom\ncaught getter\ncaught size\n",
        ),
        (
            "rejects",
            OVERRIDES_REJECT,
            "abc\ncaught text failed\ncaught read failed\n",
        ),
    ] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = velt_by_units_in(dir.path(), "1", &["run", "main.velt"]);
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{what}: {stderr}");
        assert!(
            stderr.contains("units: app"),
            "{what}: not by units:\n{stderr}"
        );
        assert_eq!(String::from_utf8_lossy(&ran.stdout), prints, "{what}");
    }
}

/// Async generators whose bodies throw their declared errors (the golden
/// `lang/async_generator_errors.velt`): std's `AsyncGenerator.next` rejects with them. Its
/// definition takes its error type from std's own check (`units::finish_std`), as a
/// whole-program build gives it; std's unit kept it without one, and lowering refused the throw:
/// the build by units was built again whole-program. Built with std's unit just checked, then
/// saved and loaded from disk.
#[test]
fn a_build_by_units_lowers_the_throws_of_std_functions_std_checked() {
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let src = std::fs::read_to_string(golden.join("async_generator_errors.velt")).unwrap();
    let want = std::fs::read_to_string(golden.join("async_generator_errors.out")).unwrap();
    let disk = test_dir::TestDir::new();
    for (k, on_disk) in [(0, false), (1, true), (2, true)] {
        let dir = test_dir::TestDir::new();
        // Each build of its own source: none reuses another's.
        std::fs::write(dir.path().join("main.velt"), format!("{src}\n// {k}\n")).unwrap();
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["build", "main.velt", "-o", "main"])
            .current_dir(dir.path())
            .env("VELT_UNITS", "2")
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_UNITS_FREEZE")
            .env_remove("VELT_STD_SUMMARY_EAGER")
            .env_remove("VELT_UNITS_DISK");
        if on_disk {
            cmd.env("VELT_UNITS_DISK", disk.path());
        }
        let built = cmd.output().unwrap();
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "build {k}: {stderr}");
        assert!(
            !stderr.contains("built whole-program"),
            "build {k} lowered by units:\n{stderr}"
        );
        let exe = dir
            .path()
            .join(format!("main{}", std::env::consts::EXE_SUFFIX));
        let ran = no_window::command(exe).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
            want.replace("\r\n", "\n"),
            "build {k}"
        );
    }
}

/// A program that may panic and prints: lowering calls `panic::panicExit` and
/// `process::stdoutWritten`, hooks of modules the prelude imports through others. The units walk
/// loads what the modules it reached import, transitively, as lazy std does, so both are the
/// program's; it loaded only direct imports, and the build by units, which stubs the std
/// functions the walk doesn't reach, was built again whole-program (`VELT_LIVE_CHECK` makes
/// lowering check what it builds against the walk).
#[test]
fn a_build_by_units_keeps_the_hooks_of_modules_the_prelude_imports_through_others() {
    let dir = test_dir::TestDir::new();
    let src = "const a: number[] = [1, 2];\nconst i = a.length + 3;\nconsole.log(\"before\");\nconsole.log(a[i]);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_LIVE_CHECK", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_DISK")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert!(
        !stderr.contains("built whole-program"),
        "lowered by units:\n{stderr}"
    );
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let ran = no_window::command(exe).output().unwrap();
    assert_eq!(ran.status.code(), Some(101));
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        "before\n"
    );
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(said.contains("panic: index out of bounds"), "{said}");
}

/// std functions whose bodies throw, each in no promise group: a class called through `any`
/// without `new` (`class_object::classCallError`), and a generator's `next` that rethrows its
/// body's error (`iter::Generator.next`). Their definitions take their error types from std's own
/// check (`units::finish_std`); std's unit kept them without one, lowering refused their throws,
/// and the build by units was built again whole-program.
#[test]
fn a_build_by_units_lowers_std_functions_that_throw() {
    let programs = [
        (
            "class K { v = 1; }\nconst C: any = K;\ntry { C(); console.log(\"no throw\"); } catch (e) { console.log(\"caught\", e instanceof TypeError); }\n",
            "caught true\n",
        ),
        (
            "function* g(): Generator<number> { yield 1; throw new Error(\"boom\"); }\nconst it = g();\nconsole.log(it.next().value);\ntry { it.next(); console.log(\"no throw\"); } catch (e) { console.log(\"caught\", (e as Error).message); }\n",
            "1\ncaught boom\n",
        ),
    ];
    for (src, prints) in programs {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let built = velt_by_units(dir.path(), &["build", "main.velt", "-o", "main"]);
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{src}\n{stderr}");
        assert!(
            !stderr.contains("built whole-program"),
            "{src}\nlowered by units:\n{stderr}"
        );
        let exe = dir
            .path()
            .join(format!("main{}", std::env::consts::EXE_SUFFIX));
        let ran = no_window::command(exe).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
            prints,
            "{src}"
        );
    }
}

/// Proxy traps that throw the program's errors through std's array methods (the golden
/// `lang/proxy_member_call_errors.velt`): the app's inference raises what those std functions
/// throw (`units::raised`), and their definitions take the raised error types. They kept the
/// error types std's own check gave them, so the program's error was not caught where Node
/// catches it.
#[test]
fn a_build_by_units_lowers_the_error_types_the_program_raises_of_std_functions() {
    let dir = test_dir::TestDir::new();
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let src = std::fs::read_to_string(golden.join("proxy_member_call_errors.velt")).unwrap();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let built = velt_by_units(dir.path(), &["build", "main.velt", "-o", "main"]);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert!(
        !stderr.contains("built whole-program"),
        "lowered by units:\n{stderr}"
    );
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let ran = no_window::command(exe).output().unwrap();
    let want = std::fs::read_to_string(golden.join("proxy_member_call_errors.out")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        want.replace("\r\n", "\n")
    );
}

/// An `Error` held as `any`: its glue asks each subclass of `Error` for the member, std's
/// `DOMException` too, whose module the prelude loads. The walk that finds which of std's
/// definitions the program needs left out std's own subclasses, so lowering met a member of
/// `DOMException` left unchecked, and the program was built again whole-program.
#[test]
fn a_build_by_units_has_the_members_of_std_subclasses_of_a_class_held_as_any() {
    let dir = test_dir::TestDir::new();
    let src = "const e: Error = new RangeError(\"far\");\nconst a: any = e;\nconsole.log(a.name, a.message, a.code);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let built = velt_by_units(dir.path(), &["build", "main.velt", "-o", "main"]);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{stderr}");
    assert!(
        !stderr.contains("built whole-program"),
        "lowered by units:\n{stderr}"
    );
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let ran = no_window::command(exe).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        "RangeError far undefined\n"
    );
}

/// A check by units generates the code of a round once, as a whole-program check does: each of
/// its app rounds starts from std's unit, which holds no generated module, and gets the modules
/// the generator made in the check's earlier rounds. Without them a later round generated all
/// of them again, into a module of its own (`<generated>/…/2`), which a panic in generated code
/// then named. And its instances come in the same order (a module's `// <generator> for f<T>`
/// lines), so a place in generated code is on the same line: the generators were asked in the
/// order of the definitions' ids, and std's come first by units. `std/json_write_deep` (JSON of
/// classes, of `any`, through a replacer, a `toJSON` and a list of keys) takes two rounds.
#[test]
fn a_check_by_units_generates_the_code_of_earlier_rounds_once() {
    let dir = test_dir::TestDir::new();
    let goldens = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    let emitted = |units: bool| -> Vec<(String, Vec<String>)> {
        let to = dir.path().join(if units { "by-units" } else { "whole" });
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["check", "json_write_deep.velt"])
            .current_dir(&goldens)
            .env("VELT_EMIT_GENERATED", &to)
            .env("VELT_SEMA_TIMINGS", "1")
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_UNITS_FREEZE");
        if units {
            cmd.env("VELT_UNITS", "2");
        } else {
            cmd.env("VELT_UNITS", "off");
        }
        let out = cmd.output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        assert_eq!(checked_by_units(&stderr), units, "{stderr}");
        let mut files = vec![];
        let mut dirs = vec![to.clone()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else {
                    let rel = p.strip_prefix(&to).unwrap().to_string_lossy();
                    let text = std::fs::read_to_string(&p).unwrap();
                    let heads = text.lines().filter(|l| l.starts_with("// "));
                    files.push((rel.replace('\\', "/"), heads.map(String::from).collect()));
                }
            }
        }
        files.sort();
        files
    };
    let whole = emitted(false);
    let names: Vec<&str> = whole.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(names, ["std/encoding/json/generated/1.velt"]);
    assert!(whole[0].1.len() > 2, "{whole:?}");
    assert_eq!(emitted(true), whole);
}

/// `deepEqual` of a proxy by units (the goldens `std/deep_equal_proxy*.velt`): std's unit has
/// the bodies that ask for `Proxy` as a program without it does, and the program's `deepEqual`
/// reaches std's `equalDynamic` and `equalProxied` only through its generated instance, so they
/// are checked again for the program after the generated phase (`units::glue::after_generated`).
/// Before, they kept std's bodies, which compare a proxy as a plain object.
#[test]
fn a_build_by_units_compares_proxies_through_std_code_its_generated_functions_reach() {
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    for name in [
        "deep_equal_proxy",
        "deep_equal_proxy_named",
        "deep_equal_proxy_trap_throws",
    ] {
        let dir = test_dir::TestDir::new();
        let src = std::fs::read_to_string(golden.join(format!("{name}.velt"))).unwrap();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let built = velt_by_units(dir.path(), &["build", "main.velt", "-o", "main"]);
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{name}: {stderr}");
        assert!(checked_by_units(&stderr), "{name}: not by units:\n{stderr}");
        let exe = dir
            .path()
            .join(format!("main{}", std::env::consts::EXE_SUFFIX));
        let ran = no_window::command(exe).output().unwrap();
        let want = std::fs::read_to_string(golden.join(format!("{name}.out"))).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
            want.replace("\r\n", "\n"),
            "{name}"
        );
        let code = std::fs::read_to_string(golden.join(format!("{name}.code")));
        let code: i32 = code.map_or(0, |c| c.trim().parse().unwrap());
        assert_eq!(ran.status.code(), Some(code), "{name}");
    }
}

/// A generic class whose method returns the class at a type that triples as written out
/// (`M<{ l: X[]; p: [X, X] }>`), called through `any` (the golden
/// `lang/any_call_growing_width_mix.velt`): a build by units prints what the whole-program run
/// prints. By units the object type keeps its type arguments, and the size bound of glue counted
/// those and the unsubstituted fields, so the measured size grew by a few parts a step: lowering
/// kept making glue for a type too large to name and never finished. A build longer than its
/// limit is stopped and fails.
#[test]
fn a_build_by_units_stops_glue_for_a_type_growing_through_any_as_a_whole_program_build_does() {
    use std::io::Read;
    use std::time::{Duration, Instant};
    const LIMIT: Duration = Duration::from_secs(600);
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let name = "any_call_growing_width_mix";
    let dir = test_dir::TestDir::new();
    let src = std::fs::read_to_string(golden.join(format!("{name}.velt"))).unwrap();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut child = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_SEMA_TIMINGS", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Read on a thread, so a full pipe never blocks the build.
    let mut pipe = child.stderr.take().unwrap();
    let err = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = pipe.read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        // timing: a hang guard, not an order: a build that ends in time is the result.
        if start.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the build by units was still running after {LIMIT:?}");
        }
        // timing: polls for the exit the hang guard above bounds.
        std::thread::sleep(Duration::from_millis(50));
    };
    let stderr = err.join().unwrap();
    assert!(status.success(), "{stderr}");
    assert!(checked_by_units(&stderr), "not by units:\n{stderr}");
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let ran = no_window::command(exe).output().unwrap();
    let want = std::fs::read_to_string(golden.join(format!("{name}.out"))).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        want.replace("\r\n", "\n")
    );
}

/// An error that only the lowering finds is shown when a whole-program build has it too, once.
#[test]
fn an_error_of_the_lowering_is_a_whole_build_s() {
    let mut program = "type P0 = { a: number; b: number };\n".to_string();
    for n in 1..=28 {
        program += &format!("type P{n} = {{ l: P{0}; r: P{0} }};\n", n - 1);
    }
    program += "function far(p: P28): number {\n  return p.l.r.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.l.a;\n}\nconst f = far;\nconsole.log(f.length);\n";
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), program).unwrap();
    let built = velt_by_units(dir.path(), &["build", "main.velt", "-o", "main"]);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert_eq!(built.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("built whole-program: lowering reports"),
        "{stderr}"
    );
    let errors = stderr.lines().filter(|l| l.contains(": error: ")).count();
    assert_eq!(errors, 1, "{stderr}");
}
