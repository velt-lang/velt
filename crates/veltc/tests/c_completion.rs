//! Completions from C (#2187 step 6, docs/internals/design/c-ffi.md "Completions"): a package's C
//! sources include the toolchain's `<velt.h>`, its header declares functions taking a
//! `VeltCompletion *` (the header check reads velt.h and compares `Completion<R>` with it), and C
//! completes calls from a thread it starts and inside the call, with a number, owned bytes and a
//! string made with `velt_alloc`, and a failure; a second completion stops the program, and a
//! pending one keeps it alive (the goldens of tests/golden/lang/c_completion have these on
//! Windows without zig; on Linux and macOS a C library has no `void` function that starts a
//! thread, which a completion's C function must be). velt.h's functions reach Velt through the table the
//! completion points at, so this runs on Windows too, where the library is a DLL. These tests need
//! `VELT_ZIG` as tests/c_sources.rs's do.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod zig_env;

const HEADER: &str = "#include <stdint.h>\n#include <velt.h>\n\nvoid ccomp_double(int64_t n, VeltCompletion *done);\nvoid ccomp_text(VeltCompletion *done);\nvoid ccomp_bytes(VeltCompletion *done);\nvoid ccomp_fail(VeltCompletion *done);\nvoid ccomp_late(VeltCompletion *done);\nvoid ccomp_now(int64_t n, VeltCompletion *done);\nvoid ccomp_twice(VeltCompletion *done);\nvoid ccomp_keep(VeltCompletion *done);\nvoid ccomp_probe(int64_t n, VeltCompletion *done);\nvoid ccomp_stale(void);\nvoid ccomp_asks(VeltCompletion *done);\nint32_t ccomp_asked_after(void);\n";

/// A thread per call (`spawn`) completes it: twice its number, a string, bytes, a failure, or
/// (`ccomp_late`) bytes after 0.3 s; `ccomp_now` completes its call before it returns, and
/// `ccomp_twice` completes its call twice there. `ccomp_keep` keeps its completion after it
/// completed it, `ccomp_probe` completes its own call with its number unless C holds the same
/// pointer from `ccomp_keep` (then it completes that with 99, as a stale second completion would
/// complete another call), and `ccomp_stale` completes the kept one again. `ccomp_asks` completes
/// its call with the table's version, whether velt.h matches it and `velt_cancelled` before (100,
/// 10, 1), and `ccomp_asked_after` gives `velt_cancelled` after it completed.
const SOURCE: &str = r#"#include "ccomp.h"
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#include <unistd.h>
#endif

typedef struct {
  VeltCompletion *done;
  int64_t n;
  int kind;
} Job;

static void run(Job *j) {
  if (j->kind == 0) {
    int64_t r = j->n * 2;
    velt_complete(j->done, &r);
  } else if (j->kind == 1) {
    const char *t = "h\xc3\xa9llo from a C thread";
    size_t n = strlen(t);
    VeltBytes b;
    b.data = (uint8_t *)velt_alloc(j->done, n, 1);
    memcpy(b.data, t, n);
    b.len = n;
    b.cap = n;
    velt_complete(j->done, &b);
  } else if (j->kind == 2) {
    const char *m = "the device broke";
    velt_fail(j->done, "EIO", (const uint8_t *)m, strlen(m));
  } else {
    if (j->kind == 4) {
#ifdef _WIN32
      Sleep(300);
#else
      usleep(300000);
#endif
    }
    VeltBytes b;
    b.data = (uint8_t *)velt_alloc(j->done, 4, 1);
    for (int i = 0; i < 3; i++) b.data[i] = (uint8_t)(i + 1);
    b.len = 3;
    b.cap = 4;
    velt_complete(j->done, &b);
  }
  free(j);
}

#ifdef _WIN32
static DWORD WINAPI start(LPVOID arg) {
  run((Job *)arg);
  return 0;
}
#else
static void *start(void *arg) {
  run((Job *)arg);
  return 0;
}
#endif

static void spawn(VeltCompletion *done, int64_t n, int kind) {
  Job *j = (Job *)malloc(sizeof *j);
  j->done = done;
  j->n = n;
  j->kind = kind;
#ifdef _WIN32
  HANDLE h = CreateThread(0, 0, start, j, 0, 0);
  if (h) CloseHandle(h);
#else
  pthread_t t;
  if (pthread_create(&t, 0, start, j) == 0) pthread_detach(t);
#endif
}

void ccomp_double(int64_t n, VeltCompletion *done) { spawn(done, n, 0); }
void ccomp_text(VeltCompletion *done) { spawn(done, 0, 1); }
void ccomp_fail(VeltCompletion *done) { spawn(done, 0, 2); }
void ccomp_bytes(VeltCompletion *done) { spawn(done, 0, 3); }
void ccomp_late(VeltCompletion *done) { spawn(done, 0, 4); }

void ccomp_now(int64_t n, VeltCompletion *done) {
  int64_t r = n + 1;
  velt_complete(done, &r);
}

void ccomp_twice(VeltCompletion *done) {
  int64_t r = 1;
  velt_complete(done, &r);
  velt_complete(done, &r);
}

static VeltCompletion *kept;

void ccomp_keep(VeltCompletion *done) {
  int64_t r = 0;
  kept = done;
  velt_complete(done, &r);
}

void ccomp_probe(int64_t n, VeltCompletion *done) {
  int64_t stale = 99;
  if (done == kept) {
    velt_complete(kept, &stale);
    return;
  }
  velt_complete(done, &n);
}

void ccomp_stale(void) {
  int64_t r = 99;
  velt_complete(kept, &r);
}

static int32_t asked_after = -1;

void ccomp_asks(VeltCompletion *done) {
  const VeltCompletionFns *fns = velt_h_fns(done);
  int64_t r = (int64_t)fns->version * 100 + (fns->version >= VELT_H_VERSION) * 10 +
              velt_cancelled(done);
  velt_complete(done, &r);
  asked_after = velt_cancelled(done);
}

int32_t ccomp_asked_after(void) { return asked_after; }
"#;

const LIB: &str = r#"import { Completion } from "velt/ffi";

declare c("ccomp") async function ccomp_double(n: i64, done: Completion<i64>): void;
declare c("ccomp") async function ccomp_text(done: Completion<string>): void;
declare c("ccomp") async function ccomp_bytes(done: Completion<u8[]>): void;
declare c("ccomp") async function ccomp_fail(done: Completion<i64>): void;
declare c("ccomp") async function ccomp_late(done: Completion<u8[]>): void;
declare c("ccomp") async function ccomp_now(n: i64, done: Completion<i64>): void;
declare c("ccomp") async function ccomp_twice(done: Completion<i64>): void;
declare c("ccomp") async function ccomp_keep(done: Completion<i64>): void;
declare c("ccomp") async function ccomp_probe(n: i64, done: Completion<i64>): void;
declare c("ccomp") function ccomp_stale(): void;
declare c("ccomp") async function ccomp_asks(done: Completion<i64>): void;
declare c("ccomp") function ccomp_asked_after(): i32;

export async function run(): Promise<void> {
  // SAFETY: each C function completes its call once.
  console.log(await unsafe { ccomp_double(21) });
  // SAFETY: as above.
  console.log(await unsafe { ccomp_now(41) });
  // SAFETY: as above, with a block from `velt_alloc`.
  console.log(await unsafe { ccomp_text() });
  try {
    // SAFETY: as above.
    await unsafe { ccomp_fail() };
  } catch (e) {
    console.log(`${e.code}: ${e.message}`);
  }
  // SAFETY: as above.
  console.log(await unsafe { ccomp_bytes() });
  // SAFETY: as above.
  const all = await Promise.all([unsafe { ccomp_double(1) }, unsafe { ccomp_double(2) }]);
  console.log(all);
  // A race's loser still runs; its result is dropped (its block freed) when C completes it.
  const fast: Promise<u8[]> = Promise.resolve<u8[]>([9]);
  // SAFETY: as above.
  console.log(await Promise.race([fast, unsafe { ccomp_bytes() }]));
  // SAFETY: C completes it once, inside the call.
  console.log(await unsafe { ccomp_asks() });
  // SAFETY: it reads a number C stored.
  console.log(unsafe { ccomp_asked_after() });
}

/** A call C completes twice: the second completion stops the program. */
export async function twice(): Promise<void> {
  // SAFETY: C completes it twice, inside the call; the program stops there.
  console.log(await unsafe { ccomp_twice() });
}

/**
 * C keeps call 0's completion, 600 calls follow (each block reused about nine times), and none of
 * them gets the kept pointer; then C completes the kept one again, which stops the program.
 */
export async function stale(): Promise<void> {
  // SAFETY: C completes it once, and keeps it.
  await unsafe { ccomp_keep() };
  for (let i: i64 = 1; i <= 600; i++) {
    // SAFETY: C completes it once (with 99 only if it holds the kept pointer).
    const r = await unsafe { ccomp_probe(i) };
    if (r != i) {
      console.log(`call ${i} resolved with ${r}`);
    }
  }
  console.log("600 calls");
  // SAFETY: none: it completes call 0 again, which stops the program.
  unsafe { ccomp_stale() };
}

async function report(): Promise<void> {
  // SAFETY: C completes it once.
  const b = await unsafe { ccomp_late() };
  console.log(`after main: ${b}`);
}

/** A call C completes 0.3 s later, after `main` returned (nothing awaits it). */
export function later(): void {
  const p = report();
}
"#;

const MAIN: &str = "import { run } from \"ccomp\";\n\nasync function main() {\n  await run();\n}\n";

const TWICE: &str = "import { twice } from \"ccomp\";\n\nasync function main() {\n  console.log(\"before\");\n  await twice();\n}\n";
const STALE: &str =
    "import { stale } from \"ccomp\";\n\nasync function main() {\n  await stale();\n}\n";
const LATER: &str = "import { later } from \"ccomp\";\n\nfunction main() {\n  later();\n  console.log(\"main returns\");\n}\n";

const EXPECTED: &str =
    "42\n42\nhéllo from a C thread\nEIO: the device broke\n[ 1, 2, 3 ]\n[ 2, 4 ]\n[ 9 ]\n110\n1\n";

/// `dir/ccomp`, its C library, and `dir/app` (`main`), which allows it.
fn project(dir: &Path, header: &str) -> PathBuf {
    let pkg = dir.join("ccomp");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("native")).unwrap();
    std::fs::write(
        pkg.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"ccomp\", version: \"0.1.0\", native: { c: { ccomp: { sources: [\"native/ccomp.c\"], headers: [\"native/ccomp.h\"] } } } };\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.velt"), LIB).unwrap();
    std::fs::write(pkg.join("native/ccomp.h"), header).unwrap();
    std::fs::write(pkg.join("native/ccomp.c"), SOURCE).unwrap();
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"ccomp\"],\n  dependencies: { ccomp: { path: \"../ccomp\" } },\n};\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.velt"), MAIN).unwrap();
    std::fs::write(app.join("src/twice.velt"), TWICE).unwrap();
    std::fs::write(app.join("src/later.velt"), LATER).unwrap();
    std::fs::write(app.join("src/stale.velt"), STALE).unwrap();
    app
}

/// A shared cache for zig across tests, as tests/c_sources.rs's.
fn home(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    let shared = std::env::temp_dir().join("velt-test-c-sources-zig-cache");
    std::fs::create_dir_all(&shared).unwrap();
    let cache = home.join("cache").join("zig");
    std::fs::create_dir_all(&cache).unwrap();
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(&shared, cache.join("build-cache"));
    home
}

fn velt(dir: &Path, home: &Path, args: &[&str]) -> Output {
    velt_with(dir, home, args, &[])
}

fn velt_with(dir: &Path, home: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .envs(env.iter().copied())
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env_remove("VELT_REGISTRY_TOKEN")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn c_completes_calls_through_velt_h_from_its_threads_and_inside_the_call() {
    let Some(_zig) = zig_env::zig("build C sources that include velt.h") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project(dir.path(), HEADER);
    // Debug links the library's shared build (a DLL on Windows), release its static one.
    for args in [&["run"][..], &["run", "--release"][..]] {
        let o = velt(&app, &home, args);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            EXPECTED,
            "{args:?}: {}",
            text(&o)
        );
    }
    // Every block freed, owned results' included (the race loser's when C completed it), and
    // none used after it was freed.
    let o = velt_with(&app, &home, &["run"], &[("VELT_RC_STATS", "1")]);
    let stats = text(&o);
    let blocks = stats
        .lines()
        .find_map(|l| l.split("blocks=").nth(1))
        .unwrap_or_else(|| panic!("no rc stats: {stats}"));
    let (made, freed) = blocks.split_once('/').unwrap();
    assert_eq!(made.trim(), freed.trim(), "{stats}");
    let o = velt_with(&app, &home, &["run"], &[("VELT_RT_DEBUG_ALLOC", "1")]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(!text(&o).contains("debug-alloc"), "{}", text(&o));
}

#[test]
fn a_second_completion_stops_the_program_naming_the_function() {
    let Some(_zig) = zig_env::zig("build C sources that include velt.h") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project(dir.path(), HEADER);
    let o = velt(&app, &home, &["run", "src/twice.velt"]);
    assert_eq!(o.status.code(), Some(101), "{}", text(&o));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "before\n",
        "{}",
        text(&o)
    );
    assert!(
        text(&o).contains("velt_complete: the completion of `ccomp_twice` was completed already"),
        "{}",
        text(&o)
    );
}

/// A completion C keeps after its call is over names no later call, however often its block was
/// reused (65 * 2^19 calls on a 64-bit target), so completing it again stops the program instead
/// of completing another call: the 520th call here had call 0's pointer when a pointer named
/// the generation modulo 8.
#[test]
fn a_stale_completion_names_no_later_call() {
    let Some(_zig) = zig_env::zig("build C sources that include velt.h") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project(dir.path(), HEADER);
    for args in [
        &["run", "src/stale.velt"][..],
        &["run", "--release", "src/stale.velt"][..],
    ] {
        let o = velt(&app, &home, args);
        assert_eq!(o.status.code(), Some(101), "{args:?}: {}", text(&o));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "600 calls\n",
            "{args:?}: {}",
            text(&o)
        );
        assert!(
            text(&o).contains(
                "velt_complete: a completion was completed again after its call was over"
            ),
            "{args:?}: {}",
            text(&o)
        );
    }
}

#[test]
fn a_pending_completion_keeps_the_process_alive() {
    let Some(_zig) = zig_env::zig("build C sources that include velt.h") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    let app = project(dir.path(), HEADER);
    let o = velt(&app, &home, &["run", "src/later.velt"]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "main returns\nafter main: 1,2,3\n",
        "{}",
        text(&o)
    );
}

/// `velt native build`, which `velt publish` runs for each target, finds velt.h as a dependent's
/// build does.
#[test]
fn a_native_build_of_sources_that_include_velt_h() {
    let Some(_zig) = zig_env::zig("build C sources that include velt.h") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    project(dir.path(), HEADER);
    let o = velt(&dir.path().join("ccomp"), &home, &["native", "build"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("Built"), "{}", text(&o));
}

#[test]
fn the_header_check_compares_a_completion_with_velt_h() {
    let Some(_zig) = zig_env::zig("check C headers that include velt.h") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let home = home(dir.path());
    // The header takes an `int *` where the declaration has a completion.
    let wrong = HEADER.replace(
        "void ccomp_now(int64_t n, VeltCompletion *done);",
        "void ccomp_now(int64_t n, int *done);",
    );
    let app = project(dir.path(), &wrong);
    let o = velt(&app, &home, &["check"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("ccomp_now"), "{}", text(&o));
}
