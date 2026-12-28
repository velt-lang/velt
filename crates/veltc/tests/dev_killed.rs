//! `velt dev` killed hard (SIGKILL, `TerminateProcess`: it runs no code for it) takes its host and the
//! program along, whatever the host is at: the first check, the program alone, or a reload.

mod no_window;
mod processes;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use std::time::{Duration, Instant};

use reload_support::{Dev, Mark};
use test_dir::TestDir;

const PROGRAM: &str = "import { pid } from \"velt/process\";
function word(): string { return \"one\"; }
async function main() {
  console.log(`pid ${pid()}`);
  while (true) { await sleep(50); if (word() === \"\") break; }
}
";

/// The hang guard of a wait: without what is tested the processes stay for good.
const GUARD: Duration = Duration::from_secs(60);

/// `program` under `velt dev`, started.
fn start(program: &str, env: &[(&str, &str)]) -> (TestDir, Dev) {
    let dir = TestDir::new();
    std::fs::write(dir.path().join("main.velt"), program).expect("written");
    let dev = Dev::start_with_env(dir.path(), &[], env);
    (dir, dev)
}

/// Kills `dev` and waits for the end of `pids`.
fn killed(mut dev: Dev, pids: &[u32], what: &str) {
    assert!(
        !pids.is_empty() && pids.iter().all(|&p| processes::runs(p)),
        "{what}: {pids:?}"
    );
    dev.kill_hard();
    let at = Instant::now();
    while let Some(pid) = pids.iter().find(|&&p| processes::runs(p)) {
        if at.elapsed() > GUARD {
            #[cfg(unix)]
            // SAFETY: a plain system call on a process this test started, seen to run just now.
            unsafe {
                libc::kill(*pid as libc::pid_t, libc::SIGKILL)
            };
            panic!("{what}: process {pid} outlived `velt dev`");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{what}: gone after {} ms", at.elapsed().as_millis());
}

/// The program's process, which is its host.
fn program_of(dev: &Dev) -> u32 {
    let pid = dev.stdout_after("pid ").unwrap_or_else(|e| panic!("{e}"));
    pid.trim().parse().expect("a process id")
}

#[test]
fn at_rest() {
    let (_dir, dev) = start(PROGRAM, &[]);
    let pid = program_of(&dev);
    killed(dev, &[pid], "at rest");
}

/// The package of [`a_program_that_does_not_end_when_asked`]: only a package declares C functions.
#[cfg(unix)]
const DEAF: [(&str, &str); 3] = [
    (
        "deaf/package.velt",
        "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"deaf\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } },
};
",
    ),
    (
        "deaf/src/lib.velt",
        "declare c(\"c\") function signal(sig: i32, handler: usize): usize;
export function ignoreTheRequestToEnd() {
  // SAFETY: 15 is SIGTERM and 1 SIG_IGN, on Linux and macOS.
  unsafe { signal(15, 1); }
}
",
    ),
    (
        "package.velt",
        "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"app\", version: \"0.1.0\", allowNative: [\"deaf\"],
  dependencies: { deaf: { path: \"./deaf\" } },
};
",
    ),
];

/// A program that ignores the request to end.
#[cfg(unix)]
#[test]
fn a_program_that_does_not_end_when_asked() {
    let program = PROGRAM
        .replace(
            "import {",
            "import { ignoreTheRequestToEnd } from \"deaf\";\nimport {",
        )
        .replace(
            "  while",
            "  ignoreTheRequestToEnd();\n  console.log(\"ready\");\n  while",
        );
    let dir = TestDir::new();
    std::fs::create_dir_all(dir.path().join("deaf/src")).expect("made");
    for (file, text) in DEAF.into_iter().chain([("main.velt", &*program)]) {
        std::fs::write(dir.path().join(file), text).expect("written");
    }
    let dev = Dev::start(dir.path(), &[]);
    let pid = program_of(&dev);
    dev.wait_stdout(Mark::default(), "ready")
        .unwrap_or_else(|e| panic!("{e}"));
    killed(dev, &[pid], "a program that goes on");
}

/// While the host checks the program for the first time. (On Windows its job object ends it.)
#[cfg(unix)]
#[test]
fn during_the_first_check() {
    let (_dir, dev) = start(PROGRAM, &[]);
    let at = Instant::now();
    let host = loop {
        if let [host] = processes::started_by(dev.id())[..] {
            break host;
        }
        assert!(at.elapsed() < GUARD, "no host was started");
        std::thread::sleep(Duration::from_millis(5));
    };
    killed(dev, &[host], "during the first check");
}

/// While the host takes a save in, for longer than anyone waits.
#[test]
fn during_a_reload() {
    let (dir, dev) = start(PROGRAM, &[("VELT_DEV_CRASH_ON_RELOAD", "stay")]);
    let pid = program_of(&dev);
    let started = dev.wait_stderr(Mark::default(), "velt dev: started");
    started.unwrap_or_else(|e| panic!("{e}"));
    let mark = dev.mark();
    let edited = PROGRAM.replace("one", "two");
    std::fs::write(dir.path().join("main.velt"), edited).expect("written");
    let taken = dev.wait_stderr(mark, "velt dev: a reload that stays");
    taken.unwrap_or_else(|e| panic!("{e}"));
    killed(dev, &[pid], "during a reload");
}
