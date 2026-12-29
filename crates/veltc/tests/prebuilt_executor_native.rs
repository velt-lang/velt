//! The executor in Velt as one prebuilt object of native debug builds (velt_common
//! `std_hooks/prebuilt.rs` `EXECUTOR`, #5249): where the build cache holds it, an async program
//! calls its entry points and loads none of the executor; the object calls module_blocks.velt's
//! and the stdout writer's objects, which the program links too. Same output with the object or
//! without. The object defines std's plain functions too (`prebuilt.rs` "Entries"): a program that
//! loads std modules holding executor internals (sockets, `AbortSignal`) calls those it reaches
//! there and shares the words of state with it. A release build compiles the executor in.
//! WebAssembly's: tests/prebuilt_executor_wasm.rs.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

/// Tasks, timers, microtasks and module state, and lines printed by tasks and by `main`.
const TASKS: &str = r#"let done = 0;
const byName = new Map<string, number>();

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => resolve(), ms);
  });
}

async function work(name: string, ms: number, after: Promise<number>): Promise<number> {
  await sleep(ms);
  await after;
  done += 1;
  byName.set(name, done);
  console.log("done", name);
  return ms * 2;
}

async function main() {
  const start = performance.now();
  const b = work("b", 10, Promise.resolve(0));
  const c = work("c", 20, b);
  const all = await Promise.all([work("a", 30, c), b, c]);
  console.log(all, done, performance.now() - start >= 29);
  queueMicrotask(() => console.log("microtask"));
  await Promise.resolve();
  const s = await Promise.allSettled([Promise.resolve(1), Promise.reject(new Error("x"))]);
  console.log(s.map((r) => r.status).join(","), byName.get("a"));
}
"#;

const TASKS_OUT: &str =
    "done b\ndone c\ndone a\n[ 60, 20, 40 ] 3 true\nmicrotask\nfulfilled,rejected 3\n";

/// The manifest of the packages below, which call the platform's C library.
#[cfg(unix)]
const C_PACKAGE: &str = r#"import type { Package } from "velt/package";

export const pkg: Package = {
  name: "callback",
  version: "0.1.0",
  native: { c: { c: { unchecked: true } } },
};
"#;

/// A callback C calls on a thread it starts, and waits for: std reaches the executor by hook, without async code.
#[cfg(unix)]
const CALLBACK: &str = r#"import { CFunction, CallbackContext, NativeCallback, Out, Ptr } from "velt/ffi";

type Start = (ctx: CallbackContext) => Ptr<void> | null;

declare c("c") function pthread_create(
  t: Out<u64>,
  attr: null,
  start: CFunction<Start>,
  ctx: CallbackContext,
): i32;
declare c("c") function pthread_join(t: u64, result: null): i32;

let calls = 0;

function onThread(): void {
  using cb = new NativeCallback<Start>(
    () => {
      console.log("called");
      return null;
    },
    { thread: "any" },
  );
  const t = new Out<u64>(0);
  // SAFETY: the thread runs the callback once and is joined before `cb` is disposed.
  unsafe {
    pthread_create(t, null, cb.fn, cb.context);
    pthread_join(t.value, null);
  }
  calls += 1;
}
"#;

/// An error thrown out of a function C calls: the executor reports it and ends the process.
#[cfg(unix)]
const C_THROWS: &str = r#"import { CFunction, Ptr } from "velt/ffi";

declare c("c") function qsort(
  base: i32[],
  n: usize,
  size: usize,
  cmp: CFunction<(a: Ptr<void>, b: Ptr<void>) => i32>,
): void;

function picky(a: Ptr<void>, b: Ptr<void>): i32 {
  throw new RangeError("not compared");
}

function main() {
  console.log("sorting");
  const xs: i32[] = [2, 1];
  // SAFETY: `xs` has 2 elements of 4 bytes, which qsort only permutes.
  unsafe {
    qsort(xs, 2, 4, picky);
  }
}
"#;

/// The same with an `AbortSignal`, whose module imports the executor's internals.
const SIGNAL: &str = r#"async function main() {
  const c = new AbortController();
  setTimeout(() => c.abort(), 5);
  await new Promise<void>((resolve) => {
    setTimeout(() => resolve(), 10);
  });
  console.log(c.signal.aborted);
}
"#;

/// An error nothing catches, thrown by a task: reported by the executor, with exit code 1.
const FAILS: &str = r#"async function fail(): Promise<void> {
  await null;
  console.log("before");
  throw new Error("boom");
}

async function main() {
  await fail();
  console.log("not reached");
}
"#;

/// The debug backend shares no thread-local storage with an object on arm64 Windows
/// (`velt_codegen_cl::has_thread_local_data`): the object is a miss there, and every program
/// compiles the executor.
const SHARES: bool = !cfg!(all(windows, target_arch = "aarch64"));

const FILL: (&str, &str) = ("VELT_PREBUILT_HOOKS", "fill");
const OFF: (&str, &str) = ("VELT_PREBUILT_HOOKS", "0");

/// `velt build -v <args> a.velt` of `src` in `dir` with the build cache `dir/cache`, then the
/// program run. The build's stderr, and what the program gave.
fn velt(dir: &Path, src: &str, args: &[&str], env: &[(&str, &str)]) -> (String, Output) {
    std::fs::write(dir.join("a.velt"), src).unwrap();
    let exe = dir.join(if cfg!(windows) { "a.exe" } else { "a" });
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "-v", "a.velt", "-o"])
        .arg(&exe)
        .args(args)
        .current_dir(dir)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS")
        .envs(env.iter().copied());
    let built = cmd.output().unwrap();
    assert!(built.status.success(), "{}", text(&built.stderr));
    let ran = no_window::command(&exe).current_dir(dir).output().unwrap();
    (text(&built.stderr), ran)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

/// Fill the cache of `dir` with the objects an async program calls: the first build compiles the
/// ones the executor's calls, whose own the second then compiles.
fn fill(dir: &Path) -> String {
    let first = velt(dir, TASKS, &[], &[FILL]).0;
    first + &velt(dir, TASKS, &[], &[FILL]).0
}

/// Did the build find the executor's object: named by whichever of its modules it asked for first.
fn linked(err: &str) -> bool {
    err.lines().any(|l| {
        (l.strip_prefix("velt: prebuilt hooks: std/lang/hooks/"))
            .and_then(|m| m.strip_suffix(": object found"))
            .is_some_and(|m| m.starts_with("sched") || m == "program_thread")
    })
}

/// How many functions a `-v` build says it generated code for.
fn functions(err: &str) -> usize {
    (err.lines())
        .find(|l| l.starts_with("velt: codegen"))
        .and_then(|l| l.split_once(" of ")?.1.split(' ').next()?.parse().ok())
        .unwrap_or_else(|| panic!("no function count in\n{err}"))
}

/// The std lines a `-v` build says it loaded.
fn std_lines(err: &str) -> usize {
    (err.lines())
        .find_map(|l| l.strip_suffix(" std lines loaded"))
        .and_then(|l| l.trim_start_matches("velt:").trim().parse().ok())
        .unwrap_or_else(|| panic!("no std line count in\n{err}"))
}

/// With the object in the cache a debug build calls it and loads none of the executor; the
/// program prints what it prints without. A release build never does.
#[test]
fn an_async_program_calls_the_executor_s_object_in_a_debug_build() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let (off, ran) = velt(dir, TASKS, &[], &[OFF]);
    assert_eq!(text(&ran.stdout), TASKS_OUT);
    let filled = fill(dir);
    let (served, ran) = velt(dir, TASKS, &[], &[]);
    assert_eq!(text(&ran.stdout), TASKS_OUT, "{}", text(&ran.stderr));
    assert_eq!(linked(&served), SHARES, "{served}\n--- the fill:\n{filled}");
    if SHARES {
        assert!(
            std_lines(&served) + 15_000 < std_lines(&off),
            "{} std lines with the object, {} without",
            std_lines(&served),
            std_lines(&off)
        );
    }
    let (release, ran) = velt(dir, TASKS, &["--release"], &[]);
    assert_eq!(text(&ran.stdout), TASKS_OUT);
    assert!(!linked(&release), "{release}");
}

/// Reads a file, and holds no `any`.
const READS: &str = r#"import { readFile } from "velt/fs";

async function main() {
  console.log((await readFile("a.velt")).length > 0);
}
"#;

/// [`READS`], and what a read says that fails: the object's word of how it went is the program's.
const READS_AND_FAILS: &str = r#"import { readFile } from "velt/fs";

async function main() {
  for (const path of ["a.velt", "missing", ".", "a.velt"]) {
    try {
      console.log(path, (await readFile(path)).length > 0);
    } catch (e) {
      console.log(path, e.message);
    }
  }
}
"#;

/// A program that reads a file checks none of std's code for a value held as `any`: neither the
/// blocking pool nor what the object says its code does with an error's `cause` brings it in. The bound is
/// a tenth over what was checked when it was set.
#[test]
fn a_program_that_reads_a_file_checks_little_of_std() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let (served, ran) = velt(dir, READS, &[], &[("VELT_SEMA_TIMINGS", "1")]);
    assert_eq!(text(&ran.stdout), "true\n", "{}", text(&ran.stderr));
    if !SHARES {
        return;
    }
    assert!(linked(&served), "{served}");
    // The totals: `velt-sema:   bodies: std     121.4 ms  x936`.
    let line = served.lines().rfind(|l| l.contains("bodies: std"));
    let count = line.and_then(|l| l.rsplit_once(" x")?.1.trim().parse::<usize>().ok());
    let checked = count.unwrap_or_else(|| panic!("no count: {served}"));
    assert!(checked <= 600, "{checked} bodies of std checked");
}

/// The object says nothing of an error's `cause` to a program that links it, and the program keeps
/// the causes it gives, whatever way of the executor's an error takes.
#[test]
fn an_error_keeps_its_cause_beside_the_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    for name in [
        "error_cause_through_executor",
        "error_cause_unnamed",
        "error_cause_printed",
    ] {
        let read = |end: &str| std::fs::read_to_string(goldens.join(format!("{name}.{end}")));
        let (served, ran) = velt(dir, &read("velt").unwrap(), &[], &[]);
        assert_eq!(
            text(&ran.stdout),
            read("out").unwrap().replace('\r', ""),
            "{name}"
        );
        assert_eq!(
            text(&ran.stderr),
            read("stderr").unwrap_or_default().replace('\r', ""),
            "{name}"
        );
        assert_eq!(linked(&served), SHARES, "{served}");
    }
}

/// Two connections at once over the loopback address, a signal that aborts, and an environment
/// variable read, with the executor's modules loaded for them.
const SERVER: &str = r#"import { connect, listen } from "velt/net";

async function main() {
  const server = await listen("127.0.0.1:0");
  const served = (async (): Promise<number> => {
    let n = 0;
    for (let i = 0; i < 2; i++) {
      const c = await server.accept();
      const got = await c.read(16);
      n += got.length;
      await c.writeBytes(got);
      c.close();
    }
    return n;
  })();
  const ask = async (text: string): Promise<string> => {
    const c = await connect(`127.0.0.1:${server.port}`);
    await c.write(text);
    const got = await c.read(16);
    c.close();
    return new TextDecoder().decode(got).toUpperCase();
  };
  console.log(await Promise.all([ask("one"), ask("three")]), await served);
  server.close();
}
"#;

/// The size of the program [`velt`] built last: on Linux of its code, as the debug information and
/// the symbols, which Windows keeps in a file of their own, outweigh it.
fn size(dir: &Path) -> u64 {
    let exe = dir.join(if cfg!(windows) { "a.exe" } else { "a" });
    if !cfg!(target_os = "linux") {
        return std::fs::metadata(exe).unwrap().len();
    }
    use object::{Object, ObjectSection};
    let file = std::fs::read(exe).unwrap();
    let file = object::File::parse(&file[..]).unwrap();
    let code = |s: &object::Section| s.kind() == object::SectionKind::Text;
    file.sections().filter(code).map(|s| s.size()).sum()
}

/// A program that loads the executor's internals calls the object for the functions it defines:
/// it checks and compiles a third of the functions at most (the executor's threads' own, which C
/// calls, are only the object's), and prints the same. Of the object it keeps what it reaches.
#[test]
fn a_program_with_executor_internals_calls_the_object_too() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    for (src, out) in [(SIGNAL, "true\n"), (SERVER, "[ 'ONE', 'THREE' ] 8\n")] {
        let (err, ran) = velt(dir, src, &[], &[OFF]);
        assert_eq!(text(&ran.stdout), out, "{}", text(&ran.stderr));
        let (without, size_without) = (functions(&err), size(dir));
        let (err, ran) = velt(dir, src, &[], &[]);
        assert_eq!(text(&ran.stdout), out, "{}", text(&ran.stderr));
        assert_eq!(linked(&err), SHARES, "{err}");
        if SHARES {
            let with = functions(&err);
            assert!(with * 3 < without, "{with} functions, {without} without");
            // The server is larger with the objects: 574,190 bytes on Linux, 534,270 without
            // (7.5 %), and more on Windows: a fifth is a guess, both sizes are printed. Its own debug
            // code got 9 % smaller, the object's
            // didn't, and some functions are in both. Once std's functions have one name each
            // (#7417) those copies go: then this is to be `size_without` again.
            let most = match (src == SERVER, cfg!(windows)) {
                (true, true) => size_without * 120 / 100,
                (true, false) => size_without * 110 / 100,
                (false, _) => size_without,
            };
            let size = size(dir);
            println!("{size} bytes with the prebuilt objects, {size_without} without");
            assert!(size < most, "{size} bytes, {size_without} without\n{src}");
        }
    }
}

/// With std's functions in the build cache as well, which `velt cache warm` stores (an install runs
/// it), such a program links both: the cached functions, the object and the program's own code
/// name the executor's words of state alike.
#[test]
fn a_program_links_cached_functions_and_the_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let out = "[ 'ONE', 'THREE' ] 8\n";
    for hooks in [&[][..], &[OFF]] {
        let stored = [hooks, &[("VELT_STD_OBJECT_FILL", "1")]].concat();
        for env in [&stored, hooks] {
            let (err, ran) = velt(dir, SERVER, &[], env);
            assert_eq!(text(&ran.stdout), out, "{}", text(&ran.stderr));
            assert_eq!(linked(&err), SHARES && hooks.is_empty(), "{err}");
            let served = err.lines().find(|l| l.starts_with("velt: std cache: "));
            assert!(served.is_some(), "{err}");
        }
    }
}

/// A program without the executor.
const NO_EXECUTOR: &str = "console.log(\"a-b\".split(\"-\"));\n";

/// A program without the executor links none of its object, though std's plain functions are in it:
/// its executable stays as small.
#[test]
fn a_program_without_the_executor_links_no_object_of_it() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let (err, ran) = velt(dir, NO_EXECUTOR, &[], &[]);
    assert_eq!(text(&ran.stdout), "[ 'a', 'b' ]\n");
    assert!(!linked(&err), "{err}");
}

/// A caught panic, and an error made without a message whose class has a getter for it.
const CAUGHT: &str = r#"import { catchPanic } from "velt/task";

class Late extends Error {
  override get message(): string {
    return "from the getter";
  }
}

async function main() {
  const e: any = new Late();
  console.log(`${e.message}`);
  try {
    await catchPanic(async () => {
      const xs: number[] = [];
      console.log(xs[2] + 1);
    });
  } catch (e) {
    console.log("after");
  }
}
"#;

/// A module constant read before its line ran.
const EARLY: &str = r#"const aborts = new AbortController();

function early(): boolean {
  return AT > 0;
}

console.log("before");
const was = early();
const AT = Date.now();
console.log(was, early(), aborts.signal.aborted);
"#;

/// What std tells by an address or decides from a function's body holds with the object: a caught
/// panic unwinds the program's frames, a constant that `Date.now()` initializes is not there
/// before its line ran, and an error made without a message reads its class's getter.
#[test]
fn what_the_program_decides_is_as_without_the_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let cases = [
        (CAUGHT, "from the getter\nafter\n", 0),
        (EARLY, "before\n", 1),
    ];
    for (src, out, code) in cases {
        let (_, off) = velt(dir, src, &[], &[OFF]);
        let (err, on) = velt(dir, src, &[], &[]);
        assert_eq!(text(&on.stdout), out, "{}", text(&on.stderr));
        assert_eq!(text(&off.stdout), out);
        assert_eq!(text(&on.stderr), text(&off.stderr));
        assert_eq!(
            (on.status.code(), off.status.code()),
            (Some(code), Some(code))
        );
        assert_eq!(linked(&err), SHARES, "{err}");
    }
}

/// What ends the program goes through the object too: the report of an uncaught error, what was
/// printed before it, and the exit code are those of a program without the object.
#[test]
fn an_uncaught_error_is_reported_as_without_the_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let (_, off) = velt(dir, FAILS, &[], &[OFF]);
    let (err, on) = velt(dir, FAILS, &[], &[]);
    assert_eq!(linked(&err), SHARES, "{err}");
    assert_eq!(text(&on.stdout), "before\n");
    assert_eq!(text(&on.stderr), text(&off.stderr));
    assert!(text(&on.stderr).contains("boom"), "{}", text(&on.stderr));
    assert_eq!((on.status.code(), off.status.code()), (Some(1), Some(1)));
}

/// A program that gives C a callback and has no async code reaches the executor by hook alone: it
/// links the object and the ones that calls. So does one that then reads a file on the blocking
/// pool, whose module is the executor's own.
#[cfg(unix)]
#[test]
fn a_program_with_a_c_callback_links_the_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("package.velt"), C_PACKAGE).unwrap();
    let alone =
        format!("{CALLBACK}\nfunction main() {{\n  onThread();\n  console.log(calls);\n}}\n");
    fill(dir);
    for hooks in [&[][..], &[OFF]] {
        let (err, ran) = velt(dir, &alone, &[], hooks);
        assert_eq!(text(&ran.stdout), "called\n1\n", "{}", text(&ran.stderr));
        assert_eq!(linked(&err), hooks.is_empty(), "{err}");
    }
    for hooks in [&[][..], &[OFF]] {
        let (err, ran) = velt(dir, C_THROWS, &[], hooks);
        assert_eq!(text(&ran.stdout), "sorting\n");
        assert_eq!(
            text(&ran.stderr),
            "Uncaught RangeError: not compared at a.velt:11:3\n"
        );
        assert_eq!(ran.status.code(), Some(1));
        assert_eq!(linked(&err), hooks.is_empty(), "{err}");
    }
    let reads = format!(
        "import {{ readFile }} from \"velt/fs\";\n{CALLBACK}\nasync function main() {{\n  \
         onThread();\n  const text = await readFile(\"a.velt\");\n  \
         console.log(calls, text.length > 0);\n}}\n"
    );
    let (err, ran) = velt(dir, &reads, &[], &[]);
    assert!(linked(&err), "{err}");
    assert_eq!(
        text(&ran.stdout),
        "called\n1 true\n",
        "{}",
        text(&ran.stderr)
    );
}

/// A closure the program gives the executor is called by the object, which was compiled without
/// the program: both must say the same of whether a `() => void` throws, whatever closures the
/// program has (#7066).
#[test]
fn a_closure_kept_by_the_executor_is_called_as_the_program_made_it() {
    const FIRST_RUNS: &str = r#"import { catchPanic } from "velt/task";

async function late(): Promise<string> {
  await yieldNow();
  return "y";
}

async function main() {
  let n = 0;
  const v = await catchPanic(
    async () => await late(),
    () => {
      n++;
    },
  );
  console.log(v, n);
}
"#;
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    for hooks in [&[][..], &[OFF]] {
        let (err, ran) = velt(dir, FIRST_RUNS, &[], hooks);
        assert_eq!(text(&ran.stdout), "y 1\n", "{}", text(&ran.stderr));
        assert_eq!(linked(&err), hooks.is_empty(), "{err}");
    }
}

/// Functions of std the object must have ready. One that starts to throw, or that calls a function it is
/// given, which may, falls out of the object: every debug program that uses it then compiles it, and all
/// that it calls, and nothing says so.
const READY: &[&str] = &[
    "std/fs/whole/ready::fileText",
    "std/fs/whole/ready::kernelText",
    "std/fs/whole/ready::went",
    "std/fs/whole/pseudo_path::kernelPath",
];

/// How many plain functions the object has at least: 1,800 when this was set.
const READY_COUNT: usize = 1700;

/// The object `fill` left in the cache of `dir` has its plain functions ready ([`READY`]).
fn has_its_entries(dir: &Path) {
    let manifests = std::fs::read_dir(dir.join("cache/warm/hooks")).unwrap();
    let texts = manifests.map(|m| std::fs::read_to_string(m.unwrap().path()).unwrap_or_default());
    let entries = |text: &str| text.matches("velt_obj_").count();
    let object = texts.max_by_key(|t| entries(t)).unwrap();
    assert!(
        entries(&object) >= READY_COUNT,
        "{} entries",
        entries(&object)
    );
    for name in READY {
        let symbol = format!("velt_obj_{}", velt_vir::mangle::mangle(name));
        assert!(object.contains(&symbol), "`{name}` isn't ready");
    }
}

/// A build that starts from std's unit calls the objects too, hooks and plain functions alike,
/// though its std has them all checked: it compiles no more functions than a whole-program build
/// that calls them, and the program does the same, reports of errors and exit codes included.
#[test]
fn a_build_from_std_s_unit_calls_the_objects() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    if SHARES {
        has_its_entries(dir);
    }
    let units = dir.join("units");
    let disk = ("VELT_UNITS_DISK", units.to_str().unwrap());
    let made = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "a.velt"])
        .current_dir(dir)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .envs([disk, ("VELT_UNITS", "2"), ("VELT_UNITS_MAKE", "1")])
        .output()
        .unwrap();
    assert!(made.status.success(), "{}", text(&made.stderr));
    #[cfg(unix)]
    std::fs::write(dir.join("package.velt"), C_PACKAGE).unwrap();
    // The executor reached by a hook alone, and by another once the program has async code.
    #[cfg(unix)]
    let calls_c =
        format!("{CALLBACK}\nasync function main() {{\n  onThread();\n  console.log(calls);\n}}\n");
    #[cfg(not(unix))]
    let calls_c = String::from(TASKS);
    // The unit serves no program with a `get message()` of an error.
    let caught = CAUGHT.replace("override get message()", "own()");
    assert_ne!(caught, CAUGHT);
    for src in [
        TASKS,
        SIGNAL,
        SERVER,
        &caught,
        FAILS,
        &calls_c,
        READS_AND_FAILS,
    ] {
        let (without, whole) = velt(dir, src, &[], &[("VELT_UNITS", "off")]);
        let say = ("VELT_UNITS_SAY", "1");
        let (err, ran) = velt(dir, src, &[], &[disk, say, ("VELT_UNITS", "always")]);
        assert!(err.contains("std's unit loaded from disk"), "{err}");
        let whole_after_all = err.contains("whole-program") || err.contains("can't serve");
        assert!(!whole_after_all, "{err}");
        assert_eq!(linked(&err), SHARES, "{err}");
        assert_eq!(text(&ran.stdout), text(&whole.stdout));
        assert_eq!(text(&ran.stderr), text(&whole.stderr));
        assert_eq!(ran.status.code(), whole.status.code());
        if src == READS_AND_FAILS && SHARES {
            // The read itself is a call into the object (std/fs/whole/ready.velt).
            let object = dir.join(if cfg!(windows) { "a.obj" } else { "a.o" });
            let entry = b"velt_obj__V3stdP2fsP5wholeP5readyN8fileText";
            let own = std::fs::read(object).unwrap();
            assert!(own.windows(entry.len()).any(|w| w == entry));
            let said = text(&ran.stdout);
            assert!(said.contains("missing ENOENT: "), "{said}");
            let of_dir = "\n. EISDIR: illegal operation on a directory, read\n";
            assert!(said.contains(of_dir), "{said}");
        }
        let (with, without) = (functions(&err), functions(&without));
        assert!(
            with * 100 <= without * 105,
            "{with} functions from the unit, {without} whole-program:\n{src}"
        );
    }
    // Nor is the executor's object looked for where the program has no use for it.
    let env = [disk, ("VELT_UNITS_SAY", "1"), ("VELT_UNITS", "2")];
    let (err, ran) = velt(dir, NO_EXECUTOR, &[], &env);
    assert_eq!(text(&ran.stdout), "[ 'a', 'b' ]\n");
    assert!(err.contains("std's unit loaded from disk"), "{err}");
    assert!(!err.contains("whole-program"), "{err}");
    assert!(!linked(&err), "{err}");
}

/// The tests of std's own modules that reach state the executor's object works on, which no other
/// program can import, with the object in the cache: the buffers of std's writer, whose object comes
/// with the executor's and would keep others; a kept object of a class, which the program lays out by
/// itself; and pauses of the scheduler that only they ask for, which the object's code lacks.
#[test]
fn std_s_tests_of_the_object_s_state_pass_beside_it() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    for test in ["stdout_thread", "inspect_layout_text", "sched_order_grant"] {
        let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("test")
            .arg(std.join(format!("lang/hooks/{test}.test.velt")))
            .arg("--no-cache")
            .current_dir(dir)
            .env("VELT_STD", &std)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env_remove("VELT_STD_OBJECT_FILL")
            .env_remove("VELT_PREBUILT_HOOKS")
            .output()
            .unwrap();
        let out = text(&o.stdout);
        assert!(o.status.success(), "{test}: {out}\n{}", text(&o.stderr));
        assert!(out.contains(" passed; 0 failed"), "{test}: {out}");
    }
}

/// The class of thrown values that are no `Error` (std/lang/hooks/thrown.velt) brings the text of
/// every `any` with it, about 200 KB of code. A program that throws errors alone has none of it,
/// neither for the object it links nor for `JSON.stringify`, which hands on what a `toJSON` throws
/// (#7066); one that throws another value has it.
#[test]
fn only_a_program_that_throws_other_values_has_their_class() {
    const ERRORS: &str = r#"async function late(n: number): Promise<string> {
  await yieldNow();
  if (n > 1) {
    throw new RangeError("late");
  }
  return JSON.stringify({ n });
}

async function main() {
  try {
    console.log(await late(1));
    await late(2);
  } catch (e) {
    console.log(e.message);
  }
}
"#;
    /// A text of that class alone, in the program's static data.
    const ITS_TEXT: &[u8] = b"a value without a text";
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    fill(dir);
    let other = ERRORS.replace("new RangeError(\"late\")", "(\"late\" as any)");
    for (src, has) in [(ERRORS, false), (other.as_str(), true)] {
        for hooks in [&[][..], &[OFF]] {
            let (err, ran) = velt(dir, src, &[], hooks);
            let out = text(&ran.stdout);
            assert_eq!(out, "{\"n\":1}\nlate\n", "{}", text(&ran.stderr));
            assert_eq!(linked(&err), hooks.is_empty(), "{err}");
            let exe = std::fs::read(dir.join(format!("a{}", std::env::consts::EXE_SUFFIX)));
            let found = (exe.unwrap().windows(ITS_TEXT.len())).any(|w| w == ITS_TEXT);
            assert_eq!(found, has, "hooks {hooks:?}:\n{src}");
        }
    }
}
