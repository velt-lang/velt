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

/// `src` built in `dir` with `options`, `VELT_PREBUILT_HOOKS` set to `hooks` and the variables
/// `env`, and run: whether it has the unwinder. A release build is stripped, so the unwinder shows by what it asks the C
/// library for, the tables of the code it unwinds through (one of two names, by its version).
fn has_unwinder(
    dir: &Path,
    src: &str,
    hooks: Option<&str>,
    env: &[(&str, &Path)],
    options: &[&str],
    want: &str,
) -> bool {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.env_remove("VELT_PREBUILT_HOOKS")
        .env("VELT_HOME", dir.join("home"))
        .envs(env.iter().copied());
    if let Some(hooks) = hooks {
        velt.env("VELT_PREBUILT_HOOKS", hooks);
    }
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
    let has = |src: &str, hooks: Option<&str>, options: &[&str]| {
        let want = if src == PLAIN { "20 10\n" } else { "1\n" };
        has_unwinder(dir.path(), src, hooks, &[], options, want)
    };
    assert!(!has(PLAIN, Some("0"), &["--release"]), "release");
    // The names looked for are the unwinder's.
    assert!(has(CATCHING, Some("0"), &["--release"]), "catching");
    // The build that fills the cache links none of the prebuilt objects: the next one does.
    has(PLAIN, Some("fill"), &[]);
    assert!(!has(PLAIN, None, &[]), "with std's prebuilt objects");
    // The executor's object is there in two versions: one that catches links the other.
    assert!(
        has(CATCHING, None, &[]),
        "catching with the prebuilt objects"
    );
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
    let fill = ("VELT_STD_OBJECT_FILL", Path::new("1"));
    // Filling compiles every function std keeps for the program: each kind of program first once.
    for (first, second, options) in [
        (CATCHING, PLAIN, &[][..]),
        (PLAIN, CATCHING, &["--release"]),
    ] {
        let dir = test_dir::TestDir::new();
        let cache = dir.path().join("cache");
        let cache = ("VELT_BUILD_CACHE", cache.as_path());
        let has = |src: &str, env: &[(&str, &Path)]| {
            let want = if src == PLAIN { "20 10\n" } else { "1\n" };
            has_unwinder(dir.path(), src, Some("0"), env, options, want)
        };
        has(first, &[cache, fill]);
        has(second, &[cache, fill]);
        assert!(!has(PLAIN, &[cache]), "{options:?}");
        assert!(has(CATCHING, &[cache]), "{options:?}");
    }
}
