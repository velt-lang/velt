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

const HEADER: &str = "#include <stdint.h>\n#include <velt.h>\n\nvoid ccomp_double(int64_t n, VeltCompletion *done);\nvoid ccomp_text(VeltCompletion *done);\nvoid ccomp_bytes(VeltCompletion *done);\nvoid ccomp_fail(VeltCompletion *done);\nvoid ccomp_late(VeltCompletion *done);\nvoid ccomp_now(int64_t n, VeltCompletion *done);\nvoid ccomp_twice(VeltCompletion *done);\n";

/// A thread per call (`spawn`) completes it: twice its number, a string, bytes, a failure, or
/// (`ccomp_late`) bytes after 0.3 s; `ccomp_now` completes its call before it returns, and
/// `ccomp_twice` completes its call twice there.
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
"#;

const LIB: &str = r#"import { Completion } from "velt/ffi";

declare c("ccomp") async function ccomp_double(n: i64, done: Completion<i64>): void;
declare c("ccomp") async function ccomp_text(done: Completion<string>): void;
declare c("ccomp") async function ccomp_bytes(done: Completion<u8[]>): void;
declare c("ccomp") async function ccomp_fail(done: Completion<i64>): void;
declare c("ccomp") async function ccomp_late(done: Completion<u8[]>): void;
declare c("ccomp") async function ccomp_now(n: i64, done: Completion<i64>): void;
declare c("ccomp") async function ccomp_twice(done: Completion<i64>): void;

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
}

/** A call C completes twice: the second completion stops the program. */
export async function twice(): Promise<void> {
  // SAFETY: C completes it twice, inside the call; the program stops there.
  console.log(await unsafe { ccomp_twice() });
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
const LATER: &str = "import { later } from \"ccomp\";\n\nfunction main() {\n  later();\n  console.log(\"main returns\");\n}\n";

const EXPECTED: &str =
    "42\n42\nhéllo from a C thread\nEIO: the device broke\n[ 1, 2, 3 ]\n[ 2, 4 ]\n[ 9 ]\n";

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
