//! C calling back into Velt (#2187 step 5, docs/internals/design/c-ffi.md "Function pointers"):
//! what the goldens (tests/golden/lang/c_functions) can't check, as its exit code differs by
//! build. A panic in a function C calls through a pointer never unwinds through C's frames, even
//! with a `catchPanic` up the stack: the process ends at the C function's boundary (a debug
//! build's panic report, a release build's abort), as for `@export`.

use std::path::Path;
use std::process::Output;

mod no_window;
#[allow(dead_code)]
mod reload_support;
#[allow(dead_code)]
mod runtime_support;
mod test_dir;
#[cfg(unix)]
mod zig_env;

/// A package `cb` calling the platform's C library (unchecked: the header check needs zig,
/// tests/c_headers.rs), with `lib` as its source, and a program allowing it, with `main`.
fn project(dir: &Path, lib: &str, main: &str) {
    let pkg = dir.join("cb");
    let app = dir.join("app");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        pkg.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"cb\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"cb\"],\n  dependencies: { cb: { path: \"../cb\" } },\n};\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.velt"), main).unwrap();
}

fn velt(dir: &Path, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.join("app"))
        .env("NO_COLOR", "1")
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

const SORTING_LIB: &str = r#"import { CFunction, Ptr } from "velt/ffi";

declare c("c") function qsort(
  base: i32[],
  n: usize,
  size: usize,
  cmp: CFunction<(a: Ptr<void>, b: Ptr<void>) => i32>,
): void;

function fussy(a: Ptr<void>, b: Ptr<void>): i32 {
  // SAFETY: qsort passes pointers to elements of the i32 array it sorts.
  const x = unsafe { Ptr.read(Ptr.cast<i32>(a), 0) };
  if (x < 0) {
    panic(`can't compare ${x}`);
  }
  return 0;
}

export function sorted(xs: i32[]): i32[] {
  // SAFETY: `xs` has `xs.length` elements of 4 bytes, which qsort only permutes.
  unsafe {
    qsort(xs, xs.length as usize, 4, fussy);
  }
  return xs;
}
"#;

const CATCHING_MAIN: &str = r#"import { catchPanic } from "velt/task";
import { sorted } from "cb";

async function sortSome(): Promise<i32> {
  return sorted([2, -1, 3])[0];
}

async function main() {
  console.log(sorted([2, 1]).length);
  try {
    console.log(await catchPanic(sortSome));
  } catch (e) {
    console.log("caught");
  }
  console.log("after");
}
"#;

#[test]
fn a_panic_in_a_c_function_pointer_does_not_unwind_into_c() {
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    project(dir.path(), SORTING_LIB, CATCHING_MAIN);
    for args in [
        &["run"][..],
        &["run", "--release"][..],
        &["run", "--release", "-g"][..],
    ] {
        let o = velt(dir.path(), args);
        let out = text(&o);
        assert!(!o.status.success(), "velt {args:?}:\n{out}");
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "2\n",
            "velt {args:?}:\n{out}"
        );
        assert!(
            out.contains("panic: can't compare -1") && !out.contains("caught"),
            "velt {args:?}:\n{out}"
        );
    }
}

// `NativeCallback<F>`: closures C calls through a function pointer and its user data. These need
// `VELT_ZIG` to build the C helper, as tests/c_export.rs's do, and run on Unix (the helper
// starts a pthread).

#[cfg(unix)]
#[path = "c_callbacks/c_str.rs"]
mod c_str;

#[cfg(unix)]
mod native {
    use super::*;

    const HEADER: &str = "#include <stdint.h>\n\ntypedef void (*each_fn)(int32_t, void *);\ntypedef int32_t (*map_fn)(int32_t, void *);\nvoid h_each(int32_t n, each_fn f, void *ctx);\nvoid h_each_thread(int32_t n, each_fn f, void *ctx);\nint32_t h_map(int32_t x, map_fn f, void *ctx);\nint32_t h_map_thread(int32_t x, map_fn f, void *ctx);\nvoid h_keep(map_fn f, void *ctx);\nint32_t h_fire(int32_t x);\nvoid h_detach(int32_t n, int32_t delay_ms, each_fn f, void *ctx);\nvoid h_sleep(int32_t ms);\nvoid h_exit_handshake(void);\nvoid h_wait_taken(void);\nvoid h_resume(void);\ntypedef int32_t (*log_fn)(int32_t, const char *, void *);\ntypedef int32_t (*name_fn)(const char *);\nint32_t h_log(log_fn f, void *ctx);\nint32_t h_log_thread(log_fn f, void *ctx);\nint32_t h_log_null(log_fn f, void *ctx);\nint32_t h_names(name_fn f);\nint32_t h_name_null(name_fn f);\nint32_t h_names_long(name_fn f);\ntypedef void (*tell_fn)(int32_t, const char *, void *);\nvoid h_tell_thread(int32_t n, tell_fn f, void *ctx);\ntypedef int32_t (*maybe_fn)(const char *, void *);\ntypedef void (*maybe_note_fn)(int32_t, const char *, const char *, void *);\ntypedef int32_t (*maybe_name_fn)(const char *);\nint32_t h_maybe(maybe_fn f, void *ctx);\nvoid h_maybe_thread(maybe_note_fn f, void *ctx);\nint32_t h_maybe_name(maybe_name_fn f);\n";

    const SOURCE: &str = r#"#include "h.h"
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

void h_each(int32_t n, each_fn f, void *ctx) {
  for (int32_t i = 0; i < n; i++) f(i, ctx);
}

struct job { int32_t n; each_fn f; void *ctx; int32_t x; map_fn g; int32_t r; };

static void *run_each(void *p) {
  struct job *j = p;
  for (int32_t i = 0; i < j->n; i++) j->f(i, j->ctx);
  return 0;
}

void h_each_thread(int32_t n, each_fn f, void *ctx) {
  struct job j = { n, f, ctx, 0, 0, 0 };
  pthread_t t;
  if (pthread_create(&t, 0, run_each, &j) == 0) pthread_join(t, 0);
}

int32_t h_map(int32_t x, map_fn f, void *ctx) { return f(x, ctx); }

static void *run_map(void *p) {
  struct job *j = p;
  j->r = j->g(j->x, j->ctx);
  return 0;
}

int32_t h_map_thread(int32_t x, map_fn f, void *ctx) {
  struct job j = { 0, 0, ctx, x, f, 0 };
  pthread_t t;
  if (pthread_create(&t, 0, run_map, &j) == 0) pthread_join(t, 0);
  return j.r;
}

static map_fn kept;
static void *kept_ctx;

void h_keep(map_fn f, void *ctx) { kept = f; kept_ctx = ctx; }

int32_t h_fire(int32_t x) { return kept(x, kept_ctx); }

static void *run_detached(void *p) {
  struct job *j = p;
  if (j->x > 0) usleep((useconds_t)j->x * 1000);
  for (int32_t i = 0; i < j->n; i++) j->f(i, j->ctx);
  free(j);
  return 0;
}

void h_detach(int32_t n, int32_t delay_ms, each_fn f, void *ctx) {
  struct job *j = malloc(sizeof *j);
  *j = (struct job){ n, f, ctx, delay_ms, 0, 0 };
  pthread_t t;
  if (pthread_create(&t, 0, run_detached, j) == 0) pthread_detach(t);
}

void h_sleep(int32_t ms) { usleep((useconds_t)ms * 1000); }

static int taken_r, resume_w;

void h_exit_handshake(void) {
  int a[2], b[2];
  if (pipe(a) != 0 || pipe(b) != 0) abort();
  taken_r = a[0];
  resume_w = b[1];
  char fds[32];
  snprintf(fds, sizeof fds, "%d,%d", a[1], b[0]);
  setenv("VELT_STDOUT_EXIT_FDS", fds, 1);
}

void h_wait_taken(void) {
  char c;
  if (read(taken_r, &c, 1) != 1) abort();
}

void h_resume(void) {
  if (write(resume_w, "r", 1) != 1) abort();
}

int32_t h_log(log_fn f, void *ctx) {
  return f(1, "hello", ctx) + f(2, "w\xc3\xb6rld, a line long enough for the heap", ctx);
}

struct log_job { log_fn f; void *ctx; int32_t r; };

static void *run_log(void *p) {
  struct log_job *j = p;
  j->r = j->f(3, "from C's thread", j->ctx);
  return 0;
}

int32_t h_log_thread(log_fn f, void *ctx) {
  struct log_job j = { f, ctx, 0 };
  pthread_t t;
  if (pthread_create(&t, 0, run_log, &j) == 0) pthread_join(t, 0);
  return j.r;
}

int32_t h_log_null(log_fn f, void *ctx) { return f(0, 0, ctx); }

int32_t h_names(name_fn f) { return f("alpha") + f("beta"); }

int32_t h_name_null(name_fn f) { return f(0); }

int32_t h_names_long(name_fn f) {
  return f("the first name C passes, long enough to be a heap string")
    + f("the second name C passes, longer than a short string");
}

struct tell_job { int32_t n; tell_fn f; void *ctx; };

/* One buffer for every line: a queued call keeps a copy, not C's bytes. */
static void *run_tell(void *p) {
  struct tell_job *j = p;
  char line[64];
  for (int32_t i = 0; i < j->n; i++) {
    snprintf(line, sizeof line, "line %d from C's thread, long enough for the heap", i % 10);
    j->f(i, line, j->ctx);
  }
  memset(line, 'x', sizeof line - 1);
  return 0;
}

void h_tell_thread(int32_t n, tell_fn f, void *ctx) {
  struct tell_job j = { n, f, ctx };
  pthread_t t;
  if (pthread_create(&t, 0, run_tell, &j) == 0) pthread_join(t, 0);
}

int32_t h_maybe(maybe_fn f, void *ctx) {
  return f(0, ctx) * 1000 + f("a string long enough to be kept on the heap", ctx);
}

struct maybe_job { maybe_note_fn f; void *ctx; };

static void *run_maybe(void *p) {
  struct maybe_job *j = p;
  char line[64];
  snprintf(line, sizeof line, "%s", "from C's thread, long enough for the heap");
  j->f(0, 0, "beta", j->ctx);
  j->f(1, line, 0, j->ctx);
  j->f(2, 0, 0, j->ctx);
  memset(line, 'x', sizeof line - 1);
  return 0;
}

void h_maybe_thread(maybe_note_fn f, void *ctx) {
  struct maybe_job j = { f, ctx };
  pthread_t t;
  if (pthread_create(&t, 0, run_maybe, &j) == 0) pthread_join(t, 0);
}

int32_t h_maybe_name(maybe_name_fn f) { return f(0) * 1000 + f("beta"); }
"#;

    const LIB: &str = r#"import { CFunction, CStr, CallbackContext, NativeCallback } from "velt/ffi";
import { channel } from "velt/sync";

type Each = (i: i32, ctx: CallbackContext) => void;
type Map = (x: i32, ctx: CallbackContext) => i32;

declare c("h") function h_each(n: i32, f: CFunction<Each>, ctx: CallbackContext): void;
declare c("h") function h_each_thread(n: i32, f: CFunction<Each>, ctx: CallbackContext): void;
declare c("h") function h_map(x: i32, f: CFunction<Map>, ctx: CallbackContext): i32;
declare c("h") function h_map_thread(x: i32, f: CFunction<Map>, ctx: CallbackContext): i32;
declare c("h") function h_keep(f: CFunction<Map>, ctx: CallbackContext): void;
declare c("h") function h_fire(x: i32): i32;
declare c("h") function h_detach(n: i32, delayMs: i32, f: CFunction<Each>, ctx: CallbackContext): void;
declare c("h") function h_sleep(ms: i32): void;
declare c("h") function h_exit_handshake(): void;
declare c("h") function h_wait_taken(): void;
declare c("h") function h_resume(): void;

type Log = (level: i32, text: CStr, ctx: CallbackContext) => i32;
type Tell = (i: i32, text: CStr, ctx: CallbackContext) => void;
type Name = (name: CStr) => i32;
type Maybe = (text: CStr | null, ctx: CallbackContext) => i32;
type MaybeNote = (i: i32, text: CStr | null, more: CStr | null, ctx: CallbackContext) => void;
type MaybeName = (name: CStr | null) => i32;

declare c("h") function h_log(f: CFunction<Log>, ctx: CallbackContext): i32;
declare c("h") function h_log_thread(f: CFunction<Log>, ctx: CallbackContext): i32;
declare c("h") function h_tell_thread(n: i32, f: CFunction<Tell>, ctx: CallbackContext): void;
declare c("h") function h_log_null(f: CFunction<Log>, ctx: CallbackContext): i32;
declare c("h") function h_names(f: CFunction<Name>): i32;
declare c("h") function h_name_null(f: CFunction<Name>): i32;
declare c("h") function h_names_long(f: CFunction<Name>): i32;
declare c("h") function h_maybe(f: CFunction<Maybe>, ctx: CallbackContext): i32;
declare c("h") function h_maybe_thread(f: CFunction<MaybeNote>, ctx: CallbackContext): void;
declare c("h") function h_maybe_name(f: CFunction<MaybeName>): i32;

/** C calls `f` with NULL, then a line, on this thread: `1000 * f(NULL) + f(line)`. */
export function maybeLengths(f: (text: string | null) => i32): i32 {
  using cb = new NativeCallback<Maybe>(f);
  // SAFETY: h_maybe calls back during the call only.
  return unsafe { h_maybe(cb.fn, cb.context) };
}

/**
 * C calls `f` with (NULL, "beta"), (a line, NULL) and (NULL, NULL) from a thread it starts and
 * joins: queued.
 */
export function maybeOnCThread(
  f: (i: i32, text: string | null, more: string | null) => void,
): NativeCallback<MaybeNote> {
  const cb = new NativeCallback<MaybeNote>(f);
  // SAFETY: h_maybe_thread calls back during the call only.
  unsafe {
    h_maybe_thread(cb.fn, cb.context);
  }
  return cb;
}

function lengthOrNone(name: string | null): i32 {
  return name === null ? -1 : (name.length as i32);
}

/** The same through a `CFunction`: `1000 * f(NULL) + f("beta")`. */
export function maybeName(): i32 {
  // SAFETY: h_maybe_name calls back during the call only.
  return unsafe { h_maybe_name(lengthOrNone) };
}

/** C calls `f` with two lines on this thread (`CStr`s as `string`s): the sum of its results. */
export function logLines(f: (level: i32, text: string) => i32): i32 {
  using cb = new NativeCallback<Log>(f);
  // SAFETY: h_log calls back during the call only.
  return unsafe { h_log(cb.fn, cb.context) };
}

/** C calls back on a thread it starts (`thread: "any"`) with a line. */
export function logOnCThread(): i32 {
  using cb = new NativeCallback<Log>((level, text) => level * 100 + (text.length as i32), {
    thread: "any",
  });
  // SAFETY: h_log_thread joins its thread before it returns.
  return unsafe { h_log_thread(cb.fn, cb.context) };
}

/** A callback C's threads tell lines to, queued with `bytes` for the lines in the ring. */
export function teller(f: (i: i32, text: string) => void, bytes: usize): NativeCallback<Tell> {
  return new NativeCallback<Tell>(f, { bytes: bytes });
}

/** C tells `cb` `n` lines from a thread it starts and joins: the calls are queued. */
export function tellOnCThread(cb: NativeCallback<Tell>, n: i32): void {
  // SAFETY: h_tell_thread calls back during the call only.
  unsafe {
    h_tell_thread(n, cb.fn, cb.context);
  }
}

/** C passes NULL for the `CStr`. */
export function logNull(): i32 {
  using cb = new NativeCallback<Log>((level, text) => text.length as i32);
  // SAFETY: wrong on purpose: C passes NULL for a `const char *` Velt reads.
  return unsafe { h_log_null(cb.fn, cb.context) };
}

/** The same with a `thread: "any"` callback. */
export function logNullAnyThread(): i32 {
  using cb = new NativeCallback<Log>((level, text) => text.length as i32, { thread: "any" });
  // SAFETY: wrong on purpose, as `logNull`.
  return unsafe { h_log_null(cb.fn, cb.context) };
}

function nameLength(name: string): i32 {
  return name.length as i32;
}

/** A top-level function C calls with `const char *`s (`CFunction`). */
export function namesLength(): i32 {
  // SAFETY: h_names calls back during the call only.
  return unsafe { h_names(nameLength) };
}

/** A function that takes its `string` (moves it into an array, dropped at its end). */
function takenLength(name: string): i32 {
  const kept = [name];
  return kept[0].length as i32;
}

/** Heap-length names through `CFunction`s: one reads its copy (C's side drops it), one takes it. */
export function longNames(): string {
  // SAFETY: h_names_long calls back during the call only.
  const read = unsafe { h_names_long(nameLength) };
  // SAFETY: as above.
  const taken = unsafe { h_names_long(takenLength) };
  return `${read} ${taken}`;
}

/** The same with NULL. */
export function nameNull(): i32 {
  // SAFETY: wrong on purpose, as `logNull`.
  return unsafe { h_name_null(nameLength) };
}

/** An exit's handshake (std's `VELT_STDOUT_EXIT_FDS`): `waitTaken` returns once it took the
 * program's buffers, and the exit goes on at `resume`. */
export function exitHandshake(): void {
  // SAFETY: no precondition.
  unsafe {
    h_exit_handshake();
  }
}

export function waitTaken(): void {
  // SAFETY: `exitHandshake` made the pipe.
  unsafe {
    h_wait_taken();
  }
}

export function resume(): void {
  // SAFETY: as `waitTaken`.
  unsafe {
    h_resume();
  }
}

/** Waits for the `n` calls a detached C thread makes: the callback keeps the program alive. */
export async function waitAll(n: i32): Promise<string> {
  const seen = channel<i32>(n as number);
  const sender = seen;
  using cb = new NativeCallback<Each>((i) => {
    sender.trySend(i);
  }, { capacity: 4096 });
  // SAFETY: all n calls are received before `cb` is disposed.
  unsafe {
    h_detach(n, 0, cb.fn, cb.context);
  }
  let last = -1;
  for (let k = 0; k < n; k++) {
    const i = (await seen.receive()) ?? -1;
    if (i !== last + 1) {
      return `out of order at ${i}`;
    }
    last = i;
  }
  return `received ${n}`;
}

/** A detached C thread calls `f` with 0..n-1 after `delayMs`; C keeps the pair until then. */
export function startLate(n: i32, delayMs: i32, f: (i: i32) => void): NativeCallback<Each> {
  const cb = new NativeCallback<Each>(f);
  // SAFETY: the caller keeps `cb` alive (it ends the program from the callback).
  unsafe {
    h_detach(n, delayMs, cb.fn, cb.context);
  }
  return cb;
}

/** A detached C thread calls a `thread: "any"` closure that throws, after `delayMs`. */
export function throwLater(delayMs: i32): NativeCallback<Each> {
  const cb = new NativeCallback<Each>((i) => {
    throw new Error(`thrown on C's thread ${i}`);
  }, { thread: "any" });
  // SAFETY: the caller keeps `cb` alive until the process ends.
  unsafe {
    h_detach(1, delayMs, cb.fn, cb.context);
  }
  return cb;
}

/** Sleeps in C. */
export function sleepC(ms: i32): void {
  // SAFETY: no precondition.
  unsafe {
    h_sleep(ms);
  }
}

/** Calls `each` with 0..n-1, from C, on this thread. */
export function each(n: i32, each: (i: i32) => void): void {
  using cb = new NativeCallback<Each>(each);
  // SAFETY: h_each calls back during the call only.
  unsafe {
    h_each(n, cb.fn, cb.context);
  }
}

/** The same from a thread C starts and joins: the calls are queued to the program. */
export function eachOnCThread(n: i32, each: (i: i32) => void): NativeCallback<Each> {
  const cb = new NativeCallback<Each>(each);
  // SAFETY: h_each_thread calls back during the call only.
  unsafe {
    h_each_thread(n, cb.fn, cb.context);
  }
  return cb;
}

/** `f(x)` from C, on this thread. */
export function map(x: i32, f: (x: i32) => i32): i32 {
  using cb = new NativeCallback<Map>(f);
  // SAFETY: h_map calls back during the call only.
  return unsafe { h_map(x, cb.fn, cb.context) };
}

/** `x * k` from a thread C starts, run there (`thread: "any"`). */
export function scaleOnCThread(x: i32, k: i32): i32 {
  using cb = new NativeCallback<Map>((v) => v * k, { thread: "any" });
  // SAFETY: h_map_thread calls back during the call only.
  return unsafe { h_map_thread(x, cb.fn, cb.context) };
}

/** `f(x)` from a thread C starts, without `thread: "any"`: a result can't be queued. */
export function mapOnCThread(x: i32, f: (x: i32) => i32): i32 {
  using cb = new NativeCallback<Map>(f);
  // SAFETY: h_map_thread calls back during the call only.
  return unsafe { h_map_thread(x, cb.fn, cb.context) };
}

/** C keeps a callback past its disposal, then calls it. */
export function callAfterDispose(): i32 {
  const cb = new NativeCallback<Map>((x) => x + 1);
  // SAFETY: wrong on purpose: C keeps the pair, and calls it after `cb` is disposed.
  unsafe {
    h_keep(cb.fn, cb.context);
  }
  cb[Symbol.dispose]();
  // SAFETY: as above.
  return unsafe { h_fire(1) };
}

/** Registers `f` with C, which calls it on `fire`; the callback lives until disposed. */
export function keep(f: (x: i32) => i32): NativeCallback<Map> {
  const cb = new NativeCallback<Map>(f);
  // SAFETY: C keeps the pair; the caller disposes the callback after its last `fire`.
  unsafe {
    h_keep(cb.fn, cb.context);
  }
  return cb;
}

/** C calls the callback it keeps. */
export function fire(x: i32): i32 {
  // SAFETY: `keep` registered a live callback first.
  return unsafe { h_fire(x) };
}

/** A callback whose closure calls C, which calls the callback again. */
export function reenter(): i32 {
  const cb = new NativeCallback<Map>((x) => {
    // SAFETY: the pair kept below is alive.
    return x > 3 ? x : unsafe { h_fire(x + 1) };
  });
  // SAFETY: C keeps the pair until the end of this function, which disposes `cb` last.
  unsafe {
    h_keep(cb.fn, cb.context);
  }
  // SAFETY: as above.
  return unsafe { h_fire(0) };
}
"#;

    /// `dir/h`, the C helper's package, and `dir/app` (`main`), which allows it.
    pub(super) fn helper_project(dir: &Path, main: &str) {
        let pkg = dir.join("h");
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::create_dir_all(pkg.join("native")).unwrap();
        std::fs::write(
            pkg.join("package.velt"),
            "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"h\", version: \"0.1.0\", native: { c: { h: { sources: [\"native/h.c\"], headers: [\"native/h.h\"] } } } };\n",
        )
        .unwrap();
        std::fs::write(pkg.join("src/lib.velt"), LIB).unwrap();
        std::fs::write(pkg.join("native/h.h"), HEADER).unwrap();
        std::fs::write(pkg.join("native/h.c"), SOURCE).unwrap();
        let app = dir.join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        std::fs::write(
            app.join("package.velt"),
            "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"h\"],\n  dependencies: { h: { path: \"../h\" } },\n};\n",
        )
        .unwrap();
        std::fs::write(app.join("src/main.velt"), main).unwrap();
    }

    /// `velt` in `dir/app` with `env`, sharing a zig cache across tests (tests/c_export.rs).
    pub(super) fn run(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
        let home = dir.join("home");
        let shared = std::env::temp_dir().join("velt-test-c-sources-zig-cache");
        std::fs::create_dir_all(&shared).unwrap();
        let cache = home.join("cache").join("zig");
        std::fs::create_dir_all(&cache).unwrap();
        let _ = std::os::unix::fs::symlink(&shared, cache.join("build-cache"));
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(args)
            .current_dir(dir.join("app"))
            .env("NO_COLOR", "1")
            .env("VELT_HOME", &home)
            .env("VELT_REGISTRY", home.join("registry"));
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    /// Debug links the helper's shared library, release its archive.
    pub(super) fn modes() -> Vec<&'static [&'static str]> {
        vec![&["run", "--release"], &["run"]]
    }

    /// Runs `main` in each build with the debug allocator; its stdout, after checking the exit
    /// `code` and that the allocator found nothing.
    pub(super) fn check(main: &str, code: i32) -> Vec<String> {
        let Some(_zig) = zig_env::zig("build C sources calling back into Velt") else {
            return vec![];
        };
        reload_support::build_runtime();
        let dir = test_dir::TestDir::new();
        helper_project(dir.path(), main);
        let mut outs = vec![];
        for args in modes() {
            let o = run(dir.path(), args, &[("VELT_RT_DEBUG_ALLOC", "1")]);
            let all = text(&o);
            assert_eq!(o.status.code(), Some(code), "velt {args:?}:\n{all}");
            assert!(!all.contains("velt debug-alloc:"), "velt {args:?}:\n{all}");
            outs.push(all);
        }
        outs
    }

    #[test]
    fn c_calls_a_closure_with_captured_state_and_its_captures_are_freed() {
        let main = r#"import { channel } from "velt/sync";
import { each, map } from "h";

function main() {
  const seen = channel<i32>(16);
  const offset: i32[] = [100, 200];
  each(3, (i) => {
    seen.trySend(i + offset[1]);
  });
  const got: i32[] = [];
  while (true) {
    const v = seen.tryReceive();
    if (v === null) {
      break;
    }
    got.push(v);
  }
  console.log(got.join(","));
  const label = "x".repeat(3);
  console.log(map(20, (x) => x * 2 + (label.length as i32)));
}
"#;
        for out in check(main, 0) {
            assert!(out.starts_with("200,201,202\n43\n"), "{out}");
        }
        // Every block given back: the closure and what it captured are dropped with the slot.
        let dir = test_dir::TestDir::new();
        helper_project(dir.path(), main);
        for args in modes() {
            let o = run(dir.path(), args, &[("VELT_RC_STATS", "1")]);
            let all = text(&o);
            let report = all.lines().rfind(|l| l.starts_with("rc stats: "));
            let blocks =
                report.and_then(|r| r.split_whitespace().find_map(|w| w.strip_prefix("blocks=")));
            let (a, f) = blocks.and_then(|b| b.split_once('/')).expect(&all);
            assert_eq!(a, f, "velt {args:?}: blocks allocated/freed:\n{all}");
        }
    }

    /// A detached C thread's calls keep the program alive while the callback is undisposed, as
    /// a ref'd handle does in Node: a task waiting on a channel its closure feeds gets them all.
    /// Its disposal lets the program end.
    #[test]
    fn an_undisposed_callback_keeps_the_program_alive_for_c_s_calls() {
        let main = r#"import { waitAll } from "h";

async function main() {
  console.log("start");
  console.log(await waitAll(3));
  console.log(await waitAll(2000));
  console.log("end");
}
"#;
        for out in check(main, 0) {
            assert!(
                out.starts_with("start\nreceived 3\nreceived 2000\nend\n"),
                "{out}"
            );
        }
    }

    /// Calls queued while a synchronous `main` waits in C run after it returns, as an async
    /// `main`'s do.
    #[test]
    fn a_sync_main_s_end_runs_the_calls_queued_meanwhile() {
        let main = r#"import { NativeCallback } from "velt/ffi";
import { sleepC, startLate } from "h";

let kept: NativeCallback<(i: i32, ctx: CallbackContext) => void> | null = null;

function main() {
  kept = startLate(3, 20, (i) => {
    console.log(`call ${i}`);
    if (i === 2) {
      process.exit(0);
    }
  });
  sleepC(300);
  console.log("main done");
}
"#
        .replace(
            "import { NativeCallback }",
            "import { CallbackContext, NativeCallback }",
        );
        for out in check(&main, 0) {
            assert!(
                out.starts_with("main done\ncall 0\ncall 1\ncall 2\n"),
                "{out}"
            );
        }
    }

    /// The same while the program's thread computes without printing: its buffer is written by
    /// the exiting thread once the wait is over (stdout_threads.velt), its lines before the report.
    #[test]
    fn a_throw_on_c_s_thread_keeps_what_a_quiet_program_printed() {
        let main = r#"import { throwLater } from "h";

function main() {
  const cb = throwLater(30);
  console.log("line 1");
  console.log("line 2");
  console.log("line 3");
  let x = 0;
  while (true) {
    x = (x * 31 + 7) % 1000003;
  }
}
"#;
        for out in check(main, 1) {
            assert!(out.starts_with("line 1\nline 2\nline 3\n"), "{out}");
            assert!(
                out.contains("Uncaught Error: thrown on C's thread 0"),
                "{out}"
            );
        }
    }

    /// Once the exiting thread took the program's thread's buffer, that thread's output is
    /// dropped: a line is never written by both, and nothing printed after the error goes out
    /// (stdout_threads.velt). Ordered by events: the exit takes at once and tells the program
    /// (`VELT_STDOUT_EXIT_FDS`, a pipe each way), which then prints and lets the exit go on.
    #[test]
    fn after_the_take_the_program_s_thread_prints_nothing_more() {
        let main = r#"import { exitHandshake, resume, throwLater, waitTaken } from "h";

function main() {
  console.log("line 1");
  console.log("line 2");
  console.log("line 3");
  exitHandshake();
  const cb = throwLater(0);
  waitTaken();
  for (let i = 0; i < 1000; i++) {
    console.log(i);
  }
  resume();
  while (true) {}
}
"#;
        let Some(_zig) = zig_env::zig("build C sources calling back into Velt") else {
            return;
        };
        reload_support::build_runtime();
        let dir = test_dir::TestDir::new();
        helper_project(dir.path(), main);
        for args in modes() {
            let o = run(dir.path(), args, &[]);
            let (out, all) = (String::from_utf8_lossy(&o.stdout), text(&o));
            assert_eq!(o.status.code(), Some(1), "velt {args:?}:\n{all}");
            assert_eq!(out, "line 1\nline 2\nline 3\n", "velt {args:?}:\n{all}");
        }
    }

    /// An error thrown on C's own thread (`thread: "any"`) while the program's thread runs Velt
    /// code keeps what that thread printed: its next line goes out with all it held before the
    /// process ends (out_await.velt `awaitOutput`). How many lines it prints meanwhile varies.
    #[test]
    fn a_throw_on_c_s_thread_keeps_what_the_program_printed() {
        let main = r#"import { throwLater } from "h";

function main() {
  console.log("line 1");
  console.log("line 2");
  console.log("line 3");
  const cb = throwLater(30);
  let x = 0;
  while (true) {
    for (let i = 0; i < 100000; i++) {
      x = (x * 31 + i) % 1000003;
    }
    console.log(`more ${x}`);
  }
}
"#;
        for out in check(main, 1) {
            assert!(out.starts_with("line 1\nline 2\nline 3\nmore "), "{out}");
            assert!(
                out.contains("Uncaught Error: thrown on C's thread 0"),
                "{out}"
            );
        }
    }

    #[test]
    fn a_c_thread_s_calls_are_queued_to_the_program_or_run_there_when_asked() {
        let main = r#"import { channel } from "velt/sync";
import { eachOnCThread, scaleOnCThread } from "h";

async function main() {
  const seen = channel<i32>(16);
  const sender = seen;
  const cb = eachOnCThread(4, (i) => {
    sender.trySend(i * 10);
  });
  const got: i32[] = [];
  for (let k = 0; k < 4; k++) {
    got.push((await seen.receive()) ?? -1);
  }
  cb[Symbol.dispose]();
  console.log(got.join(","));
  console.log(scaleOnCThread(7, 6));
}
"#;
        for out in check(main, 0) {
            assert!(out.starts_with("0,10,20,30\n42\n"), "{out}");
        }
    }

    /// A callback may replace module state during the C call it runs in, which the caller reached
    /// before: a read of module state shares what it takes, so the caller's row stays alive (under
    /// the debug allocator) and later reads see the new one.
    #[test]
    fn a_callback_may_change_module_state_a_loop_around_the_c_call_reads() {
        let main = r#"import { fire, keep } from "h";

class Row {
  constructor(public label: string) {}
}

let rows: Row[] = [new Row("first ".repeat(3))];

function replace(x: i32): i32 {
  rows[0] = new Row(`row ${x}`);
  return x;
}

function main() {
  using cb = keep(replace);
  const row = rows[0];
  fire(7);
  console.log(row.label.length, rows[0].label);
}
"#;
        for out in check(main, 0) {
            assert!(out.starts_with("18 row 7\n"), "{out}");
        }
    }

    #[test]
    fn misuse_stops_the_program_with_a_message() {
        for (call, message) in [
            (
                "callAfterDispose()",
                "C called a NativeCallback after it was disposed",
            ),
            (
                "reenter()",
                "was called again while it ran on the same thread",
            ),
            (
                "mapOnCThread(1, (x) => x)",
                "a C thread called a NativeCallback whose function returns a value",
            ),
        ] {
            let main = format!("import {{ callAfterDispose, mapOnCThread, reenter }} from \"h\";\n\nfunction main() {{\n  console.log({call});\n}}\n");
            for out in check(&main, 101) {
                assert!(out.contains(message), "{call}:\n{out}");
            }
        }
    }

    #[test]
    fn an_error_thrown_out_of_a_callback_is_reported_as_uncaught() {
        let main = r#"import { map } from "h";

function main() {
  console.log(map(1, (x) => {
    if (x > 0) {
      throw new RangeError(`no ${x}`);
    }
    return x;
  }));
}
"#;
        for out in check(main, 1) {
            assert!(out.contains("Uncaught RangeError: no 1"), "{out}");
        }
    }
}
