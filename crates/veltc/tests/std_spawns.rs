//! A program that never spawns starts the executor with one worker and has none of the others' code
//! (`noteStdUse("spawns")`, std/lang/hooks/sched_workers.velt `startAlone`, #7066). One that spawns,
//! however it gets there, has them: here a task runs while the code that started it computes,
//! which one worker never does, so without the note the program hangs.

mod no_window;
mod test_dir;

use std::io::Read;
use std::time::{Duration, Instant};

/// `waits` ends once another worker ran `sets`.
const MEET: &str = r#"const flag = new Atomic<i32>(0);
function waits(): void {
  while (flag.load() === 0) {}
  console.log("met");
}
async function sets(): Promise<void> {
  flag.store(1);
}
"#;

/// The ways to a spawn.
const WAYS: &[(&str, &str)] = &[
    (
        "a `spawn` in `main`",
        r#"async function main() {
  const t = spawn(sets());
  waits();
  await t;
}
"#,
    ),
    (
        "a function held as a value",
        r#"async function main() {
  const go = () => spawn(sets());
  const t = go();
  waits();
  await t;
}
"#,
    ),
    (
        "a worker named",
        r#"async function main() {
  const t = spawn(sets(), { worker: 1 });
  waits();
  await t;
}
"#,
    ),
    (
        "a method called through an `any`",
        r#"class Starter {
  go(): void {
    spawn(sets());
  }
}
async function main() {
  const s: any = new Starter();
  s.go();
  waits();
}
"#,
    ),
    (
        "a dispose",
        r#"class Ends {
  [Symbol.dispose](): void {
    spawn(sets());
  }
}
async function main() {
  {
    using e = new Ends();
  }
  waits();
}
"#,
    ),
    (
        "an async iterator",
        r#"async function* gives(): AsyncGenerator<number> {
  spawn(sets());
  yield 1;
}
async function main() {
  for await (const n of gives()) {
    waits();
  }
}
"#,
    ),
    (
        "a timer's callback",
        r#"function main() {
  setTimeout(() => {
    spawn(sets());
    waits();
  }, 1);
}
"#,
    ),
    (
        "a function out of a Map",
        r#"async function main() {
  const jobs = new Map<string, () => void>();
  jobs.set("go", () => {
    spawn(sets());
  });
  jobs.get("go")?.();
  waits();
}
"#,
    ),
    (
        "a method called through an interface",
        r#"interface Goes {
  go(): void;
}
class Here implements Goes {
  go(): void {
    spawn(sets());
  }
}
class Nowhere implements Goes {
  go(): void {}
}
async function main() {
  const all: Goes[] = [new Nowhere(), new Here()];
  for (const g of all) {
    g.go();
  }
  waits();
}
"#,
    ),
];

/// The first lowering of a program with a `spawn` starts with the check's word that it spawns. It found that
/// out only once it had the executor's code for a program without one, and lowered the program again
/// ("pass 0 grew: any_call_keys 1->3").
#[test]
fn the_first_lowering_knows_that_the_program_spawns() {
    let src = "async function later(n: number): Promise<number> { await null; return n + 1; }
async function main() { console.log(await spawn(later(1))); }
";
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main.out"])
        .current_dir(dir.path())
        .env("VELT_BUILD_CACHE", dir.path().join("cache"))
        .env("VELT_LOWER_PROFILE", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("velt-lower: pass 0: "), "{said}");
    assert!(!said.contains("velt-lower: pass 0 grew"), "{said}");
}

/// What `src` prints, built for release and run with four workers; a run that hangs is ended.
fn printed(way: &str, src: &str) -> String {
    printed_in(&test_dir::TestDir::new(), way, src)
}

/// [`printed`] of a program in `dir`.
fn printed_in(dir: &test_dir::TestDir, way: &str, src: &str) -> String {
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "main.velt", "-o", "main.out"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{way}: {said}");
    let mut run = no_window::command(dir.path().join("main.out"))
        .env("VELT_THREADS", "4")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    while run.try_wait().unwrap().is_none() {
        if Instant::now() > until {
            run.kill().unwrap();
            run.wait().unwrap();
            panic!("{way}: no other worker ran the task");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut text = String::new();
    run.stdout
        .take()
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn every_way_to_a_spawn_brings_the_other_workers() {
    for (way, main) in WAYS {
        assert_eq!(printed(way, &format!("{main}{MEET}")), "met\n", "{way}");
    }
}

/// The program's own code has no `spawn`: a package's has.
#[test]
fn a_package_s_spawn_brings_the_other_workers() {
    let dir = test_dir::TestDir::new();
    let file = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    std::fs::create_dir_all(dir.path().join("starter/src")).unwrap();
    file(
        "package.velt",
        r#"import type { Package } from "velt/package";
export const pkg: Package = {
  name: "app",
  version: "0.1.0",
  dependencies: { starter: { path: "starter" } },
};
"#,
    );
    file(
        "starter/package.velt",
        r#"import type { Package } from "velt/package";
export const pkg: Package = { name: "starter", version: "0.1.0" };
"#,
    );
    file(
        "starter/src/lib.velt",
        &format!("{MEET}export function meets(): void {{\n  spawn(sets());\n  waits();\n}}\n"),
    );
    let src = "import { meets } from \"starter\";\nasync function main() {\n  meets();\n}\n";
    assert_eq!(printed_in(&dir, "a package's code", src), "met\n");
}

/// A value installed on the workers: its task runs on worker 1 while `main` has the first.
#[test]
fn an_install_brings_the_other_workers() {
    let src = r#"import { currentWorker, installOnWorkers } from "velt/task";
async function main() {
  const inst = installOnWorkers((): number => 7);
  const at = await inst.spawnOn(1, async (f: () => number): Promise<number> => f() + Number(currentWorker()));
  console.log(at);
}
"#;
    assert_eq!(printed("installOnWorkers", src), "8\n");
}

#[test]
fn a_program_that_never_spawns_still_counts_the_workers() {
    let src = "import { workerCount } from \"velt/task\";\nasync function main() {\n  await yieldNow();\n  console.log(workerCount());\n}\n";
    assert_eq!(printed("workerCount()", src), "4\n");
}

/// With four workers asked for, one does.
#[test]
fn a_program_that_never_spawns_runs_with_one() {
    let src = r#"async function later(n: i64): Promise<i64> {
  await sleep(n);
  return n;
}
async function main() {
  const kept = later(3);
  setTimeout(() => console.log("timer"), 1);
  console.log(await Promise.all([later(2), later(1)]), await Promise.race([later(1), later(500)]));
  console.log(await kept);
}
"#;
    assert_eq!(printed("no spawn", src), "timer\n[ 2, 1 ] 1\n3\n");
}
