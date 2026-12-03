//! One LLVM version compiles release builds' IR (#4195), end to end: a system clang of exactly the
//! pinned zig's LLVM version, else the pinned zig's clang. `$VELT_CLANG` overrides both, a zig that
//! can't be had falls back to the system clang search with one warning, and objects are keyed by
//! the clang that compiled them. Scripts stand in for zig and clang, logging each start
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

/// Whether this machine has a system clang of the pinned LLVM version, which is then used instead
/// of zig's: the tests of zig's clang and of the fallback don't apply.
fn pinned_clang_here(dir: &Path) -> bool {
    let o = velt(dir, &["doctor"], &[("VELT_ZIG", &dir.join("no-zig"))]);
    let pinned = text(&o.stdout).contains("the pinned LLVM version");
    if pinned {
        eprintln!("note: a system clang of the pinned LLVM version is installed; skipping");
    }
    pinned
}

/// `dir/bin` before this machine's `PATH`.
fn path_with_bin(dir: &Path) -> (PathBuf, PathBuf) {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&path)));
    (bin, PathBuf::from(path.unwrap()))
}

/// The script `path`, a clang that says it is `banner`, logs its compiles to `log` and hands them to
/// `real`.
fn clang_of(path: &Path, banner: &str, log: &Path, real: &Path) {
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo \"{banner}\"; exit 0; fi\n\
         echo \"$*\" >> \"{}\"\nexec \"{}\" \"$@\"\n",
        log.display(),
        real.display()
    );
    write_program(path, &script);
}

/// A system clang of exactly the pinned LLVM version compiles: zig isn't started, nothing is said.
/// One of another version (`22.1.7`) doesn't: zig is tried (here it can't be had, so the build
/// says so and falls back to the search).
#[test]
fn a_system_clang_of_the_pinned_llvm_version_is_used() {
    let Some(real) = system_clang() else { return };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    hello(dir);
    let (bin, path) = path_with_bin(dir);
    let (clang_log, zig_log) = (dir.join("clang.log"), dir.join("zig.log"));
    let zig = dir.join("zig");
    write_program(
        &zig,
        &format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 1\n",
            zig_log.display()
        ),
    );
    let pin = velt_toolchain::zig::LLVM_VERSION;
    clang_of(
        &bin.join("clang"),
        &format!("clang version {pin}"),
        &clang_log,
        &real,
    );
    let env = [("VELT_ZIG", zig.as_path()), ("PATH", path.as_path())];
    let o = velt(dir, &RELEASE_BUILD, &env);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(!err.contains(FALLBACK), "{err}");
    assert_eq!(starts(&zig_log), 0, "zig was started");
    assert!(
        compiles(&clang_log) > 0,
        "the clang of the pinned version compiled: {err}"
    );
    runs_hello(dir);
    let o = velt(dir, &["doctor"], &env);
    let out = text(&o.stdout);
    let want = format!(
        "{} (clang {pin}): the pinned LLVM version",
        bin.join("clang").display()
    );
    assert!(out.contains(&want), "{out}");

    // Another version: zig is tried.
    if pinned_clang_here(dir) {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    hello(dir);
    let (bin, path) = path_with_bin(dir);
    let zig_log = dir.join("zig.log");
    let zig = dir.join("zig");
    write_program(
        &zig,
        &format!(
            "#!/bin/sh\necho \"$*\" >> \"{}\"\nexit 1\n",
            zig_log.display()
        ),
    );
    clang_of(
        &bin.join("clang"),
        "clang version 22.1.7",
        &dir.join("clang.log"),
        &real,
    );
    let env = [("VELT_ZIG", zig.as_path()), ("PATH", path.as_path())];
    let o = velt(dir, &RELEASE_BUILD, &env);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(err.contains(FALLBACK), "zig was tried: {err}");
}

/// The pinned zig's clang is the LLVM version `velt_toolchain::zig::LLVM_VERSION` says.
#[test]
fn the_pinned_llvm_version_is_the_pinned_zigs() {
    let Some(zig) = real_zig() else { return };
    let o = Command::new(&zig)
        .args(["clang", "--version"])
        .output()
        .unwrap();
    let banner = text(&o.stdout);
    let first = banner.lines().next().unwrap_or("");
    let version = first
        .strip_prefix("clang version ")
        .and_then(|v| v.split(' ').next());
    assert_eq!(version, Some(velt_toolchain::zig::LLVM_VERSION), "{banner}");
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
    if pinned_clang_here(dir) {
        return;
    }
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
    if pinned_clang_here(dir) {
        return;
    }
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

/// Whether `listener` has a connection waiting (taking it): connections are counted from the
/// backlog, so nothing waits on timing.
fn connected(listener: &std::net::TcpListener) -> bool {
    listener.set_nonblocking(true).unwrap();
    let got = listener.accept().is_ok();
    listener.set_nonblocking(false).unwrap();
    got
}

/// A proxy that accepts and never answers: the first release build gives up on the download by
/// its limit for silence and falls back; the next one doesn't connect at all, saying so in its one
/// warning; `velt doctor` downloads nothing, says the download failed and takes the failure back,
/// so the build after it tries again.
#[test]
fn a_silent_network_costs_one_build_not_every_build() {
    if system_clang().is_none() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    if pinned_clang_here(dir) {
        return;
    }
    hello(dir);
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", proxy.local_addr().unwrap());
    let home = dir.join("home");
    let run = |args: &[&str]| {
        runtime_support::build_native_runtime(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut cmd: Command = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(args)
            .current_dir(dir)
            .env("VELT_HOME", &home)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("HTTPS_PROXY", &url)
            .env("https_proxy", &url)
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .env_remove("VELT_ZIG")
            .env_remove("VELT_CLANG")
            .env_remove("VELT_RT_LINK")
            .env_remove("VELT_STD_OBJECT");
        cmd.output().unwrap()
    };
    let o = run(&RELEASE_BUILD);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(
        connected(&proxy),
        "the first build tried the download: {err}"
    );
    assert_eq!(err.matches(FALLBACK).count(), 1, "{err}");
    let o = run(&RELEASE_BUILD);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert!(!connected(&proxy), "the second build connected: {err}");
    assert_eq!(err.matches(FALLBACK).count(), 1, "{err}");
    assert!(err.contains("could not be downloaded"), "{err}");
    assert!(!err.contains("Downloading zig"), "{err}");
    let o = run(&["doctor"]);
    let out = text(&o.stdout);
    assert!(!connected(&proxy), "doctor downloaded: {out}");
    assert!(
        !text(&o.stderr).contains(FALLBACK),
        "doctor repeats the warning: {}",
        text(&o.stderr)
    );
    assert!(out.contains("the next release build tries again"), "{out}");
    assert!(
        out.contains("downloaded by the first release build"),
        "{out}"
    );
    run(&RELEASE_BUILD);
    assert!(connected(&proxy), "the build after doctor tries again");
}

/// A damaged zig, which answers its version and `--version` but compiles nothing, gets the test
/// compile the system clangs get: release builds fall back to a system clang with the warning, and
/// `velt doctor` says why in its clang line without repeating the warning.
#[test]
fn a_damaged_zig_falls_back_and_doctor_says_why() {
    if system_clang().is_none() {
        return;
    }
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    if pinned_clang_here(dir) {
        return;
    }
    hello(dir);
    let zig = dir.join("zig");
    let script = "#!/bin/sh\nif [ \"$1\" = version ]; then echo 0.17.1; exit 0; fi\n\
                  if [ \"$1 $2\" = 'clang --version' ]; then echo 'clang version 22.1.8'; exit 0; fi\n\
                  echo 'error: unable to load libLLVM' >&2; exit 1\n";
    write_program(&zig, script);
    let env = [("VELT_ZIG", zig.as_path())];
    let o = velt(dir, &RELEASE_BUILD, &env);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    let warning = err.lines().find(|l| l.starts_with(FALLBACK)).unwrap_or("");
    assert!(warning.contains("can't compile for this machine"), "{err}");
    runs_hello(dir);
    let o = velt(dir, &["doctor"], &env);
    assert!(!text(&o.stderr).contains(FALLBACK), "{}", text(&o.stderr));
    let out = text(&o.stdout);
    let clang = out.lines().find(|l| l.contains(" clang ")).unwrap_or("");
    assert!(clang.contains("can't compile for this machine"), "{out}");
}
