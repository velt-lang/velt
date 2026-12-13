//! Completions from C (#2187 step 6, docs/internals/design/c-ffi.md "Completions"): a package's C
//! sources include the toolchain's `<velt.h>`, its header declares functions taking a
//! `VeltCompletion *` (the header check reads velt.h and compares `Completion<R>` with it), and C
//! completes calls from a thread it starts and inside the call, with a number, an owned string
//! made with `velt_alloc`, and a failure. velt.h's functions reach Velt through the table the
//! completion points at, so this runs on Windows too, where the library is a DLL. These tests need
//! `VELT_ZIG` as tests/c_sources.rs's do.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod zig_env;

const HEADER: &str = "#include <stdint.h>\n#include <velt.h>\n\nvoid ccomp_double(int64_t n, VeltCompletion *done);\nvoid ccomp_text(VeltCompletion *done);\nvoid ccomp_fail(VeltCompletion *done);\nvoid ccomp_now(int64_t n, VeltCompletion *done);\n";

/// A thread per call (`spawn`) completes it: twice its number, a string, or a failure;
/// `ccomp_now` completes its call before it returns.
const SOURCE: &str = r#"#include "ccomp.h"
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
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
  } else {
    const char *m = "the device broke";
    velt_fail(j->done, "EIO", (const uint8_t *)m, strlen(m));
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

void ccomp_now(int64_t n, VeltCompletion *done) {
  int64_t r = n + 1;
  velt_complete(done, &r);
}
"#;

const LIB: &str = r#"import { Completion } from "velt/ffi";

declare c("ccomp") async function ccomp_double(n: i64, done: Completion<i64>): void;
declare c("ccomp") async function ccomp_text(done: Completion<string>): void;
declare c("ccomp") async function ccomp_fail(done: Completion<i64>): void;
declare c("ccomp") async function ccomp_now(n: i64, done: Completion<i64>): void;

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
  const all = await Promise.all([unsafe { ccomp_double(1) }, unsafe { ccomp_double(2) }]);
  console.log(all);
}
"#;

const MAIN: &str = "import { run } from \"ccomp\";\n\nasync function main() {\n  await run();\n}\n";

const EXPECTED: &str = "42\n42\nhéllo from a C thread\nEIO: the device broke\n[ 2, 4 ]\n";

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
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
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
