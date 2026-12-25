//! Only a program that catches a panic contains the unwinder (#5514). Std has functions C calls
//! (a thread's entry), whose landing pad aborts when an unwind reaches them; against glibc that pad
//! named libgcc's personality, which brought the whole unwinder into every program LLVM compiled:
//! each release build, and a debug build linking std's prebuilt objects
//! (velt_codegen_llvm `function/stop_unwind.rs`).

#![cfg(target_os = "linux")]

use std::path::Path;

mod no_window;
mod test_dir;

const PLAIN: &str = r#"
async function at(i: i64): Promise<i64> {
  const xs: i64[] = [10, 20];
  await yieldNow();
  return xs[i]!;
}

async function main() {
  const p = at(1);
  console.log(await p, await spawn(at(0)));
}
"#;

/// Runs nothing on the executor.
const NO_TASKS: &str =
    "function main() {\n  const xs = [10, 20];\n  console.log(xs[1], xs[0]);\n}\n";

const CATCHING: &str = r#"
import { catchPanic } from "velt/task";

async function at(i: i64): Promise<i64> {
  await yieldNow();
  return i;
}

async function main() {
  console.log(await catchPanic(() => at(1)));
}
"#;

/// `src` built in `dir` with `options` and `env`, and run: whether it
/// has the unwinder. A release build is stripped, so the unwinder shows by what it asks the C
/// library for, the tables of the code it unwinds through (one of two names, by its version).
fn has_unwinder(dir: &Path, src: &str, env: &[(&str, &str)], options: &[&str], want: &str) -> bool {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.env_remove("VELT_PREBUILT_HOOKS")
        .env("VELT_HOME", dir.join("home"))
        .envs(env.iter().copied());
    let o = (velt.arg("build").args(options))
        .args(["main.velt", "-o", "main"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{options:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let exe = dir.join("main");
    let o = no_window::command(&exe).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{options:?}");
    let bytes = std::fs::read(&exe).unwrap();
    let has = |sym: &[u8]| bytes.windows(sym.len()).any(|w| w == sym);
    has(b"_dl_find_object") || has(b"dl_iterate_phdr")
}

#[test]
fn only_a_program_that_catches_contains_the_unwinder() {
    if !velt_codegen_llvm::available() {
        eprintln!("note: needs clang; skipping");
        return;
    }
    let dir = test_dir::TestDir::new();
    let has = |src: &str, env: &[(&str, &str)], options: &[&str]| {
        let want = if src == CATCHING { "1\n" } else { "20 10\n" };
        has_unwinder(dir.path(), src, env, options, want)
    };
    let whole = [("VELT_PREBUILT_HOOKS", "0")];
    assert!(!has(PLAIN, &whole, &["--release"]), "release");
    // The names looked for are the unwinder's.
    assert!(has(CATCHING, &whole, &["--release"]), "catching");
    // The build that fills the cache links none of the prebuilt objects: the next one does.
    has(NO_TASKS, &[("VELT_PREBUILT_HOOKS", "fill")], &[]);
    assert!(!has(NO_TASKS, &[], &[]), "with std's prebuilt objects");
    // A debug build of a program with tasks links the executor's prebuilt object, which serves the
    // programs that catch as well, so it raises panics and has the unwinder (about 0.1 MB, in a file
    // that is smaller than without the object). Compiled with the program, the executor has none.
    let off = [("VELT_STD_OBJECT", "0")];
    assert!(!has(PLAIN, &off, &[]), "debug, all of std compiled");
}
