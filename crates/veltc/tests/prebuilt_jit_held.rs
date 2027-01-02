//! Prebuilt hook modules under `velt dev`'s JIT (veltc `std_cache/prebuilt_jit.rs`): what a
//! running program holds of a module (a function's address, a word of its own, its module state)
//! stays with it through the reloads that take a hook library, a std edit and the next library.

use std::path::Path;

mod no_window;
// The `velt dev` session only: its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// `velt build main.velt` in `dir`, storing the hook objects it misses (std from `std`).
fn fill(dir: &Path, std: &Path) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "filled"])
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Up to four workers that lock a contended `Mutex` and read and write an `RwLock` (a thread's
/// first read hands `pthread_key_create` the address of rw_end.velt's `std_rw_thread_end`), and a
/// timer that reads both and prints `TAG1 <tick>`, the tick a module-level `let` (a block of module
/// state), also using `trim` and the writer (modules of the library or kept out of it). Each
/// worker is pinned to an executor thread of its own other than `main`'s, which runs the timer:
/// stdout reaches the pipe the test reads when a thread goes idle (std `stdout_buffer.velt`), and
/// with a never-ending task on every thread (four tasks, four threads on a 4-core runner) none
/// does, and the program's lines stayed in the buffer (#4988).
const LOCKS_WATCHED: &str = r#"import { workerCount } from "velt/task";

let ticks: i64 = 0;

class T {
  n: i64 = 0;
  busy: i64 = 0;
}

class St {
  m: i64 = 0;
  r: i64 = 0;
}

async function worker(m: shared<Mutex<T>>, rw: shared<RwLock<T>>): Promise<i64> {
  let t: i64 = 0;
  while (t >= 0) {
    m.with((v) => {
      v.n += 1;
    });
    t += rw.read((v) => v.n + v.busy * 0);
    rw.write((v) => {
      v.busy = 1;
      for (let i: i64 = 0; i < 200; i++) {
        v.n += 1;
      }
      v.busy = 0;
    });
    if (t > 1000000000000) {
      t = 0;
    }
  }
  return t;
}

function main() {
  const m = shared(new Mutex<T>(new T()));
  const rw = shared(new RwLock<T>(new T()));
  const ps: Promise<i64>[] = [];
  for (let k: i64 = 1; k < workerCount() && k <= 4; k++) {
    ps.push(spawn(worker(m, rw), { worker: k }));
  }
  const s = "  x" + (process.argv.length > 99 ? "!" : "") + "  ";
  const st = new St();
  setInterval(() => {
    let seen: i64 = 0;
    for (let i: i64 = 0; i < 2000; i++) {
      seen += rw.read((v) => v.busy);
    }
    st.m = m.with((v) => v.n);
    st.r = rw.read((v) => v.n) + seen * 0;
    ticks += 1;
    console.log(`TAG1 ${ticks} ${s.trim()}`);
  }, 100);
}
"#;

/// A program whose workers lock and read through std's mutex slow path, and whose module state
/// counts the ticks, keeps running through a reload that takes the library, a std edit and the
/// reload that takes the next library, its count going on: the modules a running program holds
/// are never moved between the program and a library (`prebuilt_jit.rs` "Which modules"). The
/// mutex slow path's (`std_rw_thread_end`, whose address the C library holds) restarted the
/// program; then the workers and the reloaded code used two park tables and reader lists, and
/// the program hung after the std edit; and the blocks of module state, moved into the library,
/// started the count over.
#[test]
fn locks_on_workers_keep_running_through_std_edits_and_libraries() {
    let tmp = test_dir::TestDir::new();
    let (dir, std) = (&tmp.path().join("app"), tmp.path().join("std"));
    wasm_tools::copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("main.velt"), LOCKS_WATCHED).unwrap();
    fill(dir, &std);
    let (std_s, cache) = (
        std.display().to_string(),
        dir.join("cache").display().to_string(),
    );
    let env = [
        ("VELT_STD", std_s.as_str()),
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
        // What `fill` stores meanwhile, only a cold check looks for.
        ("VELT_DEV_WARM", "off"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    let edit = |tag: &str| {
        let mark = dev.mark();
        std::fs::write(dir.join("main.velt"), LOCKS_WATCHED.replace("TAG1", tag)).unwrap();
        mark
    };
    // Ticks `from` to `from + 5` after `mark`: the timer and the workers it waits for go on.
    let ticks = |mark, tag: &str, from: u64| {
        for k in from..from + 5 {
            let line = format!("{tag} {k} x");
            dev.wait_stdout(mark, &line)
                .unwrap_or_else(|e| panic!("{e}"));
        }
    };
    let tick = |tag: &str| -> u64 {
        let rest = dev.stdout_after(&format!("{tag} ")).unwrap();
        rest.split(' ').next().unwrap().parse().unwrap()
    };
    dev.wait_stderr(Default::default(), "hook library is linked and open")
        .unwrap();
    // The reload that takes the library.
    let mark = edit("TAG2");
    dev.wait_stderr(mark, "std/lang/string/trim: object found")
        .unwrap();
    ticks(mark, "TAG2", tick("TAG2") + 1);
    // A std edit: the modules are compiled into the program while the next library links.
    let trim = std.join("lang/string/trim.velt");
    let src = std::fs::read_to_string(&trim).unwrap();
    let mark = dev.mark();
    std::fs::write(&trim, format!("{src}// edited\n")).unwrap();
    dev.wait_stderr(mark, "velt dev: hot-swapped").unwrap();
    let mark = dev.mark();
    ticks(mark, "TAG2", tick("TAG2") + 1);
    // The edited state's objects stored: a reload links the next library, the one after takes it.
    fill(dir, &std);
    let mark = edit("TAG3");
    ticks(mark, "TAG3", tick("TAG3") + 1);
    dev.wait_stderr(mark, "hook library is linked and open")
        .unwrap();
    let mark = edit("TAG4");
    dev.wait_stderr(mark, "std/lang/string/trim: object found")
        .unwrap();
    ticks(mark, "TAG4", tick("TAG4") + 1);
    let said = dev.stderr_since(Default::default());
    let restarts: Vec<&String> = said.iter().filter(|l| l.contains("restarted")).collect();
    assert!(restarts.is_empty(), "{restarts:?}");
    // The count went on through each reload: no tag's count started over.
    let out = dev.transcript();
    for tag in ["TAG2", "TAG3", "TAG4"] {
        assert!(
            !out.contains(&format!("\n{tag} 1 x\n")),
            "{tag} started over:\n{out}"
        );
    }
}

/// A program without the executor that counts its ticks in module state: `n` and its block.
const COUNT_WATCHED: &str = r#"let n: i64 = 0;
const s = "  x" + (process.argv.length > 99 ? "!" : "") + "  ";

function main() {
  setInterval(() => {
    n += 1;
    console.log(`A ${n} ${s.trim()}`);
  }, 100);
}
"#;

/// [`COUNT_WATCHED`] with a constant a pure hook initializes (`padStart`, velt_common
/// `prebuilt.rs` `PURE`), evaluated at each use.
const PAD_WATCHED: &str = r#"let n: i64 = 0;
const pad = "7".padStart(3, "0");

function main() {
  setInterval(() => {
    n += 1;
    console.log(`A ${n} ${pad}`);
  }, 100);
}
"#;

/// [`PAD_WATCHED`] with the count and the constant static fields of a class.
const STATIC_WATCHED: &str = r#"class Counter {
  static n: i64 = 0;
  static readonly pad: string = "7".padStart(3, "0");
}

function main() {
  setInterval(() => {
    Counter.n += 1;
    console.log(`A ${Counter.n} ${Counter.pad}`);
  }, 100);
}
"#;

/// Under `velt dev`, `src` counts on through the reload that takes the library, which links the
/// object of std module `module`: the reload restarts nothing, and the count `B` prints goes on
/// from the one `A` printed.
fn counts_on_through_the_reload_that_takes_the_library(src: &str, module: &str) {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    fill(dir, &std);
    let cache = dir.join("cache").display().to_string();
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    dev.wait_stderr(Default::default(), "hook library is linked and open")
        .unwrap();
    let before = dev.stdout_after("A ").unwrap();
    let before: u64 = before.split(' ').next().unwrap().parse().unwrap();
    let mark = dev.mark();
    std::fs::write(dir.join("main.velt"), src.replace("`A ", "`B ")).unwrap();
    dev.wait_stderr(mark, &format!("{module}: object found"))
        .unwrap();
    let after = dev.stdout_after("B ").unwrap();
    let after: u64 = after.split(' ').next().unwrap().parse().unwrap();
    assert!(
        after > before,
        "B {after} after A {before}:\n{}",
        dev.transcript()
    );
    // The edit after it is checked warm again.
    let mark = dev.mark();
    std::fs::write(dir.join("main.velt"), src.replace("`A ", "`C ")).unwrap();
    dev.wait_stderr(mark, "velt dev: hot-swapped").unwrap();
    let said = dev.stderr_since(Default::default());
    assert!(!said.iter().any(|l| l.contains("restarted")), "{said:?}");
    let cold = |l: &&String| l.contains("velt dev: the cold front end");
    let why: Vec<&String> = said.iter().filter(cold).collect();
    let ready = |l: &&String| l.contains("std's prebuilt hook library is there now");
    assert!(why.len() == 1 && why.iter().all(ready), "{why:?}");
}

/// The reload that takes the library keeps the program's module state. The root file's
/// initializer calls std's string hooks, through their functions while the modules are compiled
/// in and through their entries once the library is loaded; the module state's key spelled the
/// two apart (velt_codegen_cl `dev/facts.rs`), so the reload gave the new version a block of its
/// own, and the count started over at 1.
#[test]
fn module_state_goes_on_through_the_reload_that_takes_the_library() {
    counts_on_through_the_reload_that_takes_the_library(COUNT_WATCHED, "std/lang/string/trim");
}

/// A constant initialized by a pure hook is a value evaluated at each use, its module compiled in
/// or its object in the library (velt_sema `body/pure_hooks.rs`): the stub its check called was
/// pure and the library's entry was not, so the reload that took the library gave the module
/// state a slot for `pad` and restarted the program, its count at 1.
#[test]
fn a_constant_of_a_pure_hook_is_no_module_state_with_the_library() {
    counts_on_through_the_reload_that_takes_the_library(PAD_WATCHED, "std/lang/string/fill");
}

/// [`a_constant_of_a_pure_hook_is_no_module_state_with_the_library`] for static fields.
#[test]
fn a_static_field_of_a_pure_hook_is_no_module_state_with_the_library() {
    counts_on_through_the_reload_that_takes_the_library(STATIC_WATCHED, "std/lang/string/fill");
}

/// A count in module state, and a `main` that calls std's string hooks and can throw. What std reports
/// of an error it throws is other code with the library, and is a function of its own
/// (`Glue::ReportMain`), so `main` is the same with the library and without.
const MAIN_WATCHED: &str = r#"let n: i64 = 0;

async function main() {
  const args = [" ", process.argv.length.toString(), " a "].join("").trim().toUpperCase();
  if (process.argv.length > 99) throw new Error(args);
  console.log(`main ${args}`);
  setInterval(() => {
    n += 1;
    console.log(`A ${n}`);
  }, 100);
  await sleep(1_000_000_000);
}
"#;

/// The program of `MAIN_WATCHED` in `dir`, started where the library is linked but not taken yet. Every
/// save is checked cold, as one that adds a declaration is.
fn main_watched(dir: &Path) -> reload_support::Dev {
    std::fs::write(dir.join("main.velt"), MAIN_WATCHED).unwrap();
    fill(
        dir,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
    );
    let cache = dir.join("cache").display().to_string();
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_DEV_WARM", "off"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    dev.wait_stderr(Default::default(), "hook library is linked and open")
        .unwrap();
    dev
}

/// The lines that say a reload was built again without the library.
fn went_without(said: &[String]) -> usize {
    let without = |l: &&String| l.contains("hook library the program would restart: again");
    said.iter().filter(without).count()
}

/// A reload that takes the library leaves this program's `main` as it is: both saves swap, the count goes
/// on, and none is built again without the library. A save that edits `main` restarts.
#[test]
fn a_program_that_reports_what_main_throws_goes_on_with_the_library() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let dev = main_watched(dir);
    let count = |tag: &str| -> u64 { dev.stdout_after(tag).unwrap().trim().parse().unwrap() };
    let mut before = count("A ");
    for tag in ["B ", "C "] {
        let mark = dev.mark();
        let next = MAIN_WATCHED.replace("`A ", &format!("`{tag}"));
        std::fs::write(dir.join("main.velt"), next).unwrap();
        dev.wait_stderr(mark, "velt dev: hot-swapped").unwrap();
        let after = count(tag);
        assert!(
            after > before,
            "{tag}{after} after {before}:\n{}",
            dev.transcript()
        );
        before = after;
    }
    let said = dev.stderr_since(Default::default());
    assert_eq!(went_without(&said), 0, "{said:?}");
    let taken = |l: &&String| l.contains("std's prebuilt hook library is open already");
    assert_eq!(said.iter().filter(taken).count(), 2, "{said:?}");
    assert!(!said.iter().any(|l| l.contains("restarted")), "{said:?}");
    let mark = dev.mark();
    let edited = MAIN_WATCHED.replace("main ${", "now ${");
    std::fs::write(dir.join("main.velt"), edited).unwrap();
    dev.wait_stderr(mark, "velt dev: restarted (main changed")
        .unwrap();
}

/// A reload that takes the library and would restart the program is built again with the modules compiled in
/// (`driver::decline_library`), as the library alone may be the reason. Here the save edits `main` as well,
/// so it restarts all the same, for that.
#[test]
fn a_reload_that_would_restart_with_the_library_is_built_again_without_it() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let dev = main_watched(dir);
    dev.stdout_after("A ").unwrap();
    let mark = dev.mark();
    let edited = MAIN_WATCHED.replace("main ${", "now ${");
    std::fs::write(dir.join("main.velt"), edited).unwrap();
    dev.wait_stderr(mark, "velt dev: restarted (main changed")
        .unwrap();
    dev.stdout_after("now ").unwrap();
    let said = dev.stderr_since(mark);
    assert_eq!(went_without(&said), 1, "{said:?}");
}
