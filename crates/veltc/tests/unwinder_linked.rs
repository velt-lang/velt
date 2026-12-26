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
    has(PLAIN, &[("VELT_PREBUILT_HOOKS", "fill")], &[]);
    assert!(!has(PLAIN, &[], &[]), "with std's prebuilt objects");
    // The executor's object is there in two versions: one that catches links the other.
    assert!(
        has(CATCHING, &[], &[]),
        "catching with the prebuilt objects"
    );
    let off = [("VELT_STD_OBJECT", "0")];
    assert!(!has(PLAIN, &off, &[]), "debug, all of std compiled");
}

/// The same with std's functions kept in the build cache (#7417), whichever program they were
/// compiled for: some have cleanup pads of the optimizer's, which only a program that catches
/// links.
#[test]
fn std_s_kept_functions_bring_the_unwinder_to_a_program_that_catches_only() {
    if !velt_codegen_llvm::available() {
        eprintln!("note: needs clang; skipping");
        return;
    }
    let fill = ("VELT_STD_OBJECT_FILL", "1");
    let hooks = ("VELT_PREBUILT_HOOKS", "0");
    // Filling compiles every function std keeps for the program: each kind of program first once.
    for (first, second, options) in [
        (CATCHING, PLAIN, &[][..]),
        (PLAIN, CATCHING, &["--release"]),
    ] {
        let dir = test_dir::TestDir::new();
        let cache = dir.path().join("cache");
        let cache = ("VELT_BUILD_CACHE", cache.to_str().unwrap());
        let has = |src: &str, env: &[(&str, &str)]| {
            let want = if src == PLAIN { "20 10\n" } else { "1\n" };
            has_unwinder(dir.path(), src, env, options, want)
        };
        has(first, &[hooks, cache, fill]);
        has(second, &[hooks, cache, fill]);
        assert!(!has(PLAIN, &[hooks, cache]), "{options:?}");
        assert!(has(CATCHING, &[hooks, cache]), "{options:?}");
    }
}
