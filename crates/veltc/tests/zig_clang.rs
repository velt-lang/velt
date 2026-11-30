//! The pinned zig's clang compiles release builds' IR (#4195), end to end: `$VELT_CLANG` overrides
//! it, a zig that can't be had falls back to the system clang search with one warning, and objects
//! are keyed by the clang that compiled them. Scripts stand in for zig and clang, logging each start
//! and handing it to the real one.
//!
//! The tests that need a real zig run where `$VELT_ZIG` names the pinned one (CI's jobs, through
//! `.github/actions/zig`), and fail without it when `VELT_ZIG_TESTS=1`.
#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod no_window;
mod runtime_support;
mod test_dir;

const HELLO: &str = "function main() {\n  console.log(\"hello\");\n}\n";
const RELEASE_BUILD: [&str; 5] = ["build", "a.velt", "--release", "-o", "a"];
/// The start of the warning a build gives when zig's clang can't be used.
const FALLBACK: &str = "warning: the pinned zig's clang can't be used";

/// Write the program `path` from another process: one this process holds open for writing can't be
/// started (`ETXTBSY`), and another test thread's child holds a copy of every descriptor until its
/// `exec`.
fn write_program(path: &Path, text: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod 755 \"$0\""])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = writer.stdin.take().unwrap();
    stdin.write_all(text.as_bytes()).unwrap();
    drop(stdin);
    assert!(writer.wait().unwrap().success());
}

/// The script `path`, which logs its arguments to `log` and runs `real` with them.
fn logging(path: &Path, log: &Path, real: &Path) {
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> \"{}\"\nexec \"{}\" \"$@\"\n",
        log.display(),
        real.display()
    );
    write_program(path, &script);
}

/// How many of `log`'s lines are a program's compiles since the last call: `-c` with an
/// optimization level, which the search's check of a clang (`-c` alone) has not.
fn compiles(log: &Path) -> usize {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let _ = std::fs::remove_file(log);
    text.lines()
        .filter(|l| l.split(' ').any(|a| a == "-c"))
        .filter(|l| l.split(' ').any(|a| a.starts_with("-O")))
        .count()
}

/// How many times `log`'s program was started at all.
fn starts(log: &Path) -> usize {
    std::fs::read_to_string(log).map_or(0, |t| t.lines().count())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `velt <args>` in `dir` with its own build cache, no `$VELT_CLANG` unless `env` sets one.
fn velt(dir: &Path, args: &[&str], env: &[(&str, &Path)]) -> Output {
    runtime_support::build_native_runtime(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let mut cmd: Command = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env_remove("VELT_CLANG")
        .env_remove("VELT_RT_LINK")
        .env_remove("VELT_STD_OBJECT");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

/// A system clang, for the tests that fall back to one; they pass without, as other LLVM tests do.
fn system_clang() -> Option<PathBuf> {
    velt_codegen_llvm::find_clang()
}

/// The pinned zig, if `$VELT_ZIG` names it.
fn real_zig() -> Option<PathBuf> {
    let zig = std::env::var_os("VELT_ZIG").filter(|z| !z.is_empty());
    if zig.is_none() && std::env::var_os("VELT_ZIG_TESTS").is_some_and(|v| v == "1") {
        panic!("VELT_ZIG_TESTS=1 needs VELT_ZIG");
    }
    zig.map(PathBuf::from)
}

fn hello(dir: &Path) {
    std::fs::write(dir.join("a.velt"), HELLO).unwrap();
}

fn runs_hello(dir: &Path) {
    let o = Command::new(dir.join("a")).output().unwrap();
    assert_eq!(text(&o.stdout), "hello\n", "{}", text(&o.stderr));
}

/// A zig that can't be had falls back to the system clang search, saying so in one line that names
/// the clang used, and that clang compiles (the build doesn't go to Cranelift instead).
#[test]
fn without_zig_a_release_build_uses_the_system_clang_and_says_so() {
    let Some(real) = system_clang() else { return };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    hello(dir);
    // The search outside macOS takes `clang` on `PATH` first; on macOS the newest, which a script
    // standing in for the real one can't claim to be without changing what is tested.
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let (clang, log) = (bin.join("clang"), dir.join("clang.log"));
    logging(&clang, &log, &real);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path)));
    let path = PathBuf::from(path.unwrap());
    let env = [("VELT_ZIG", dir.join("no-zig")), ("PATH", path)];
    let env: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let o = velt(dir, &RELEASE_BUILD, &env);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    let warnings: Vec<&str> = err.lines().filter(|l| l.starts_with(FALLBACK)).collect();
    assert_eq!(warnings.len(), 1, "{err}");
    assert!(warnings[0].contains("no-zig"), "says why: {err}");
    if cfg!(not(target_os = "macos")) {
        let named = format!("compiling with {}", clang.display());
        assert!(warnings[0].contains(&named), "{err}");
        assert!(compiles(&log) > 0, "the system clang compiled: {err}");
    }
    runs_hello(dir);
}

/// `$VELT_CLANG` is final: zig isn't started, nothing is said, and that clang compiles.
#[test]
fn velt_clang_overrides_zig() {
    let Some(real) = system_clang() else { return };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    hello(dir);
    let (clang_log, zig_log) = (dir.join("clang.log"), dir.join("zig.log"));
    let (clang, zig) = (dir.join("my-clang"), dir.join("zig"));
    logging(&clang, &clang_log, &real);
    write_program(
        &zig,
        &format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 1\n",
            zig_log.display()
        ),
    );
    let o = velt(
        dir,
        &RELEASE_BUILD,
        &[("VELT_CLANG", &clang), ("VELT_ZIG", &zig)],
    );
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(!err.contains(FALLBACK), "{err}");
    assert_eq!(starts(&zig_log), 0, "zig was started");
    assert!(compiles(&clang_log) > 0, "{err}");
    runs_hello(dir);
}

/// By default zig's clang compiles (`zig clang`), `velt doctor` names it with its LLVM, and its
/// objects aren't served to another clang, nor another clang's to it.
#[test]
fn zig_clang_is_the_default_and_keys_its_objects() {
    let Some(real) = real_zig() else { return };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    hello(dir);
    let (zig_log, clang_log) = (dir.join("zig.log"), dir.join("clang.log"));
    let zig = dir.join("zig");
    logging(&zig, &zig_log, &real);
    let with_zig = [("VELT_ZIG", zig.as_path())];
    let o = velt(dir, &RELEASE_BUILD, &with_zig);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(!err.contains(FALLBACK), "{err}");
    let log = std::fs::read_to_string(&zig_log).unwrap_or_default();
    assert!(
        log.lines()
            .any(|l| l.starts_with("clang ") && l.contains(" -c ")),
        "zig clang compiled:\n{log}"
    );
    assert!(compiles(&zig_log) > 0);
    runs_hello(dir);

    let o = velt(dir, &["doctor"], &with_zig);
    let out = text(&o.stdout);
    assert!(out.contains("the pinned zig's clang"), "{out}");
    assert!(out.contains("zig 0.17.1, clang "), "{out}");
    let _ = std::fs::remove_file(&zig_log);

    // The same program with a system clang compiles again: zig's objects are keyed apart.
    if let Some(system) = system_clang() {
        let clang = dir.join("my-clang");
        logging(&clang, &clang_log, &system);
        let o = velt(
            dir,
            &RELEASE_BUILD,
            &[("VELT_CLANG", &clang), ("VELT_ZIG", &zig)],
        );
        assert!(o.status.success(), "{}", text(&o.stderr));
        assert!(compiles(&clang_log) > 0, "the system clang compiled");
    }
    // Back to zig, building again (no stamp): its own objects are served, nothing compiles.
    let again = [
        ("VELT_ZIG", zig.as_path()),
        ("VELT_BUILD_STAMP", Path::new("off")),
    ];
    let o = velt(dir, &RELEASE_BUILD, &again);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(compiles(&zig_log), 0, "zig's objects were served");
}
