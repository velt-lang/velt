//! `velt build --emit lib`: the program as a shared library that a host written in C starts and
//! gives its turns (std/lang/hooks/sched_library.velt). The host below loads the library, drives
//! it until nothing is left, and prints what each call answered; its third argument names one
//! thing to do besides. Linux: the other systems don't link a library yet.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;

const HOST: &str = r#"#include <dlfcn.h>
#include <poll.h>
#include <pthread.h>
#include <semaphore.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static sem_t due;
static void wake(void *c) { (void)c; sem_post(&due); }
static void told(const char *m) { printf("told: %s\n", m); }
static void *h;
static void *get(const char *n) {
  void *f = dlsym(h, n);
  if (!f) { printf("no %s\n", n); _exit(8); }
  return f;
}
static int64_t (*run)(void);
/* A wait of at most 20 ms, and again: `lib_done` is looked at between two. */
static void wait_due(void) {
  struct timespec t;
  clock_gettime(CLOCK_REALTIME, &t);
  t.tv_nsec += 20000000;
  if (t.tv_nsec >= 1000000000) { t.tv_sec++; t.tv_nsec -= 1000000000; }
  sem_timedwait(&due, &t);
}
static int (*keep)(int);
static void *elsewhere(void *p) {
  if (p) keep(9); else printf("elsewhere %ld\n", (long)run());
  return 0;
}

int main(int argc, char **argv) {
  setvbuf(stdout, 0, _IONBF, 0);
  // "-": linked into this program (`--emit staticlib`).
  h = dlopen(strcmp(argv[1], "-") ? argv[1] : 0, RTLD_NOW);
  if (!h) { puts(dlerror()); return 9; }
  int polls = !strcmp(argv[2], "poll");
  const char *also = argc > 3 ? argv[3] : "";
  int (*start)(void (*)(void *), void *) = get("velt_start");
  int (*fd)(void) = get("velt_fd"), (*end)(void) = get("velt_end"), (*count)(void) = get("lib_count");
  int (*done)(void) = get("lib_done");
  run = get("velt_run_ready");
  keep = get("lib_keep");
  ((void (*)(void (*)(const char *)))get("velt_on_fault"))(told);
  sem_init(&due, 0, 0);
  if (!strcmp(also, "early")) keep(1);
  printf("before %ld\n", (long)run());
  printf("start %d", start(polls ? 0 : wake, 0));
  printf(", again %d\n", start(0, 0));
  printf("keep %d", keep(4));
  printf(" %d\n", keep(5));
  int64_t ms = run();
  int slices = 0, idle = 0;
  // -1 is no end: another thread may be at the program's work, and wakes this one when it is due.
  while (!done()) {
    if (ms == 0) {
      // A full slice: the rest is due at once, and each call gets somewhere.
      int was = count();
      ms = run();
      slices++;
      idle += count() == was;
      continue;
    }
    struct pollfd p = { fd(), POLLIN, 0 };
    if (polls) poll(&p, 1, ms < 0 || ms > 20 ? 20 : (int)ms); else wait_due();
    ms = run();
  }
  if (!strcmp(also, "slices")) printf("slices %d, for nothing %d\n", slices > 5, idle);
  pthread_t t;
  pthread_create(&t, 0, elsewhere, !strcmp(also, "elsewhere") ? &t : 0);
  pthread_join(t, 0);
  if (!strcmp(also, "panic")) ((void (*)(void))get("lib_panic"))();
  printf("end %d\n", end());
  int a = count();
  usleep(50000);
  printf("counted %d, goes on %d\n", a > 0, a != count());
  printf("after: end %d, run %ld, start %d\n", end(), (long)run(), start(0, 0));
  if (!strcmp(also, "late")) keep(3);
  // The other threads sleep in the library's code: a host that unloads it goes on all the same.
  printf("unloaded %d\n", dlclose(h));
  usleep(300000);
  return 0;
}
"#;

const HOST_LIB: &str = r#"import { export as cExport } from "velt/ffi";

export const turns = new Atomic<i32>(0);
/** `main` is done: what the host waits for. */
export const over = new Atomic<i32>(0);
let kept: i32[] = [];

@cExport("lib_count")
function count(): i32 {
  return turns.load("seqcst");
}

@cExport("lib_done")
function done(): i32 {
  return over.load("seqcst");
}

@cExport("lib_keep", { thread: "first" })
function keep(n: i32): i32 {
  kept.push(n);
  let sum: i32 = 0;
  for (const k of kept) {
    sum += k;
  }
  return sum;
}

@cExport("lib_panic")
function boom(): void {
  panic("from C");
}
"#;

/// Waits at timers, with a task and a Promise.all of its own.
const WAITS: &str = r#"import { over, turns } from "host";

async function named(n: i32): Promise<string> {
  await sleep(n as i64);
  return `n${n}`;
}

async function main() {
  console.log("main begins");
  const all = await Promise.all([named(3), named(1), named(2)]);
  for (let i = 0; i < 3; i++) {
    await sleep(2);
    turns.add(1, "seqcst");
  }
  console.log(`main is done ${all.join(",")} ${turns.load("seqcst")}`);
  over.store(1, "seqcst");
}
"#;

/// Prints on another thread than the host's, before and after `velt_start` returned.
const ELSEWHERE: &str = r#"import { over, turns } from "host";

async function other() {
  for (let i = 1; i <= 3; i++) {
    turns.add(1, "seqcst");
    console.log(`line ${i} of another worker`);
    await sleep(5);
  }
}

async function main() {
  await spawn(other(), { worker: 1 });
  over.store(1, "seqcst");
}
"#;

/// Three workers whose tasks never wait, still at it when `main` is done.
const BUSY: &str = r#"import { over, turns } from "host";

async function work() {
  while (true) {
    for (let i = 0; i < 20000; i++) {
      turns.add(1, "seqcst");
    }
    await yieldNow();
  }
}

async function main() {
  for (let i: i64 = 1; i <= 3; i++) {
    spawn(work(), { worker: i });
  }
  await sleep(20);
  over.store(1, "seqcst");
}
"#;

/// Three tasks on the first thread, each of whose steps is longer than a turn's slice.
const LONG: &str = r#"import { over, turns } from "host";

let order = "";

async function work(name: string) {
  for (let i = 0; i < 4; i++) {
    const from = performance.now();
    while (performance.now() - from < 5) {}
    order += name;
    turns.add(1, "seqcst");
    await yieldNow();
  }
  turns.add(1, "seqcst");
}

async function main() {
  const all = ["a", "b", "c"].map((name) => spawn(work(name), { worker: 0 }));
  for (const one of all) {
    await one;
  }
  console.log(`order ${order}`);
  over.store(1, "seqcst");
}
"#;

/// A task fails after `main`'s first wait, and nobody catches it.
const FAILS: &str = r#"import { turns } from "host";

async function late() {
  await sleep(2);
  throw new TypeError("nobody catches");
}

async function main() {
  turns.add(1, "seqcst");
  await late();
}
"#;

/// A built library and the host that runs it.
struct Built {
    dir: test_dir::TestDir,
}

impl Built {
    fn new(main: &str) -> Built {
        let dir = test_dir::TestDir::new();
        let at = dir.path();
        write(&at.join("host.c"), HOST);
        let pkg = "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = ";
        write(
            &at.join("host/package.velt"),
            &format!("{pkg}{{ name: \"host\", version: \"0.1.0\", native: {{ c: {{}} }} }};\n"),
        );
        write(&at.join("host/src/lib.velt"), HOST_LIB);
        write(
            &at.join("app/package.velt"),
            &format!(
                "{pkg}{{\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"host\"],\n  dependencies: {{ host: {{ path: \"../host\" }} }},\n}};\n"
            ),
        );
        write(&at.join("app/src/main.velt"), main);
        let o = no_window::command("cc")
            .args(["-O1", "-o", "host_run", "host.c", "-ldl", "-lpthread"])
            .current_dir(at)
            .output()
            .expect("cc");
        assert!(o.status.success(), "cc:\n{}", text(&o));
        velt_build(at, &["--emit", "lib"], "../libapp.so");
        Built { dir }
    }

    /// What the host prints and how it ends, with `args` after the library.
    fn run(&self, args: &[&str]) -> (String, Option<i32>) {
        let lib: PathBuf = self.dir.path().join("libapp.so");
        // `timeout`: a library that never ends its turns fails the test.
        let o = no_window::command("timeout")
            .arg("60")
            .arg(self.dir.path().join("host_run"))
            .arg(lib)
            .args(args)
            .env("VELT_THREADS", "4")
            .env("VELT_DEBUG_ALLOC", "1")
            .output()
            .unwrap();
        (text(&o), o.status.code())
    }
}

/// Builds the program in `at` with `args` into `output`.
fn velt_build(at: &Path, args: &[&str], output: &str) {
    let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "src/main.velt", "-o", output])
        .args(args)
        .current_dir(at.join("app"))
        .env("NO_COLOR", "1")
        .env("VELT_HOME", at.join("home"))
        .output()
        .unwrap();
    assert!(o.status.success(), "velt build {args:?}:\n{}", text(&o));
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn a_host_gives_the_program_its_turns_by_wake_and_by_poll() {
    let built = Built::new(WAITS);
    for mode in ["wake", "poll"] {
        let (out, code) = built.run(&[mode]);
        for line in [
            "before -3",
            "main begins",
            "start 0, again 1",
            "keep 4 9",
            "main is done n3,n1,n2 3",
            "elsewhere -2",
            "end 0",
            "counted 1, goes on 0",
            "after: end -3, run -3, start 1",
            "unloaded 0",
        ] {
            assert!(
                out.lines().any(|l| l == line),
                "{mode}: no `{line}`:\n{out}"
            );
        }
        assert_eq!(code, Some(0), "{mode}:\n{out}");
    }
}

#[test]
fn what_another_thread_prints_is_written() {
    let (out, code) = Built::new(ELSEWHERE).run(&["wake"]);
    // Another thread's line may stand in the middle of one that the host writes in parts.
    let at = [1, 2, 3].map(|i| out.find(&format!("line {i} of another worker\n")));
    assert!(at[0].is_some() && at.is_sorted(), "{at:?}:\n{out}");
    assert_eq!(code, Some(0), "{out}");
}

#[test]
fn an_export_for_the_first_thread_stops_the_program_elsewhere() {
    let built = Built::new(WAITS);
    for also in ["early", "elsewhere", "late"] {
        let (out, code) = built.run(&["wake", also]);
        assert!(
            out.contains("panic: ") && out.contains("lib_keep"),
            "{also}:\n{out}"
        );
        assert_eq!(code, Some(101), "{also}:\n{out}");
    }
}

#[test]
fn the_end_stops_the_tasks_on_every_worker() {
    let built = Built::new(BUSY);
    for _ in 0..5 {
        let (out, code) = built.run(&["wake"]);
        assert!(out.contains("end 0\ncounted 1, goes on 0\n"), "{out}");
        assert_eq!(code, Some(0), "{out}");
    }
}

#[test]
fn the_host_hears_of_a_fault_before_the_process_ends() {
    let (out, code) = Built::new(FAILS).run(&["wake"]);
    assert!(
        out.contains("told: Uncaught TypeError: nobody catches at "),
        "{out}"
    );
    assert_eq!(code, Some(1), "{out}");
    let (out, code) = Built::new(WAITS).run(&["wake", "panic"]);
    assert!(out.contains("told: panic: from C at "), "{out}");
    assert_eq!(code, Some(101), "{out}");
}

#[test]
fn a_turn_ends_between_two_tasks_once_its_time_is_over() {
    let built = Built::new(LONG);
    for mode in ["wake", "poll"] {
        let (out, code) = built.run(&[mode, "slices"]);
        assert!(out.contains("order abcabcabcabc\n"), "{mode}:\n{out}");
        assert!(out.contains("slices 1, for nothing 0\n"), "{mode}:\n{out}");
        assert_eq!(code, Some(0), "{mode}:\n{out}");
    }
}

#[test]
fn a_host_links_the_static_library_into_itself() {
    let built = Built::new(WAITS);
    let at = built.dir.path();
    velt_build(at, &["--emit", "staticlib"], "../libapp.a");
    let o = no_window::command("cc")
        .args([
            "-o",
            "host_all",
            "host.c",
            "-rdynamic",
            "-Wl,-u,velt_start",
            "-Wl,-u,lib_count",
            "-Wl,-u,lib_done",
        ])
        .args(["libapp.a", "-ldl", "-lpthread", "-lm"])
        .current_dir(at)
        .output()
        .expect("cc");
    assert!(o.status.success(), "cc:\n{}", text(&o));
    let o = no_window::command("timeout")
        .arg("60")
        .arg(at.join("host_all"))
        .args(["-", "wake"])
        .env("VELT_DEBUG_ALLOC", "1")
        .output()
        .unwrap();
    let out = text(&o);
    assert!(out.contains("main is done n3,n1,n2 3\n"), "{out}");
    assert_eq!(o.status.code(), Some(0), "{out}");
}

#[test]
fn a_build_leaves_the_library_alone() {
    let dir = Built::new(WAITS).dir;
    let app = dir.path().join("app");
    let out = app.join("out");
    for (kind, file) in [("lib", "libapp.so"), ("staticlib", "libapp.a")] {
        for release in [&[][..], &["--release"]] {
            let args = [&["--emit", kind][..], release].concat();
            velt_build(dir.path(), &args, &format!("out/{file}"));
            let left = std::fs::read_dir(&out).unwrap();
            let left: Vec<_> = left.map(|f| f.unwrap().file_name()).collect();
            assert_eq!(left, [file], "{args:?}");
            std::fs::remove_dir_all(&out).unwrap();
        }
        // A link that fails: a directory stands where the library goes.
        std::fs::create_dir_all(out.join(file).join("in the way")).unwrap();
        let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "src/main.velt", "--emit", kind, "-o"])
            .arg(out.join(file))
            .current_dir(&app)
            .env("VELT_HOME", dir.path().join("home"))
            .output()
            .unwrap();
        assert!(!o.status.success(), "{}", text(&o));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "{kind}");
        std::fs::remove_dir_all(&out).unwrap();
    }
}
