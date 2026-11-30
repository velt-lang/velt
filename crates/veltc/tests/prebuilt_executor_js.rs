//! The executor in Velt as one prebuilt object on a JS host (velt_common `std_hooks/prebuilt.rs`
//! `EXECUTOR`, wasm32-unknown-unknown): where the build cache holds it, an async program links it
//! and runs under Node with the turns the host drives, as with the executor compiled in. The
//! module still exports `velt_turn` and `velt_settle`, which velt_web.mjs calls (the object's
//! `kept_exports`). tests/prebuilt_executor_wasm.rs is the same on wasm32-wasip1.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// Tasks and timers: async functions awaited together and in turn, a timer's promise, a module
/// `let` written from the tasks, a microtask and a settled promise's `then`.
const TASKS: &str = r#"let done = 0;

function sleep(ms: number): Promise<void> {
  return new Promise<void>((resolve) => {
    setTimeout(() => resolve(), ms);
  });
}

async function work(ms: number): Promise<number> {
  await sleep(ms);
  done += 1;
  return ms * 2;
}

async function main() {
  const all = await Promise.all([work(20), work(5), work(10)]);
  console.log(all, done);
  queueMicrotask(() => console.log("microtask"));
  await Promise.resolve();
  const p = work(3);
  p.then((v) => console.log("then", v));
  console.log("await", await p);
  console.log("end");
}
"#;

const TASKS_OUT: &str = "[ 40, 10, 20 ] 3\nmicrotask\nthen 6\nawait 6\nend\n";

const TARGET: &str = "wasm32-unknown-unknown";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `velt run --target wasm32-unknown-unknown -v <args> a.velt` in `dir` (Node with velt_web.mjs),
/// with the repository's std, the build cache `dir/cache` and the stats of the std cache (`env`
/// adds variables). Its stdout is the program's, its stderr the build's.
fn run(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    std::fs::write(dir.join("a.velt"), TASKS).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "--target", TARGET, "-v"])
        .args(args)
        .arg("a.velt")
        .current_dir(dir)
        .env("VELT_STD", repo().join("std"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let o = cmd.output().unwrap();
    assert!(o.status.success(), "{}", text(&o.stderr));
    o
}

/// Whether the build linked the executor's object: the stats name the module of the first hook
/// looked up, then how many objects were linked.
fn linked(o: &Output) -> bool {
    let err = text(&o.stderr);
    let found = err.lines().any(|l| {
        l.starts_with("velt: prebuilt hooks: std/lang/hooks/") && l.ends_with(": object found")
    });
    found && err.contains("objects linked")
}

/// An unsigned LEB128 number at `at`, and where it ends.
fn leb(bytes: &[u8], mut at: usize) -> (u64, usize) {
    let (mut n, mut shift) = (0u64, 0);
    loop {
        let b = bytes[at];
        at += 1;
        n |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return (n, at);
        }
        shift += 7;
    }
}

/// The names the WebAssembly module `bytes` exports (its export section, id 7).
fn exports(bytes: &[u8]) -> Vec<String> {
    assert_eq!(&bytes[..4], b"\0asm", "not a WebAssembly module");
    let mut at = 8;
    while at < bytes.len() {
        let id = bytes[at];
        let (size, body) = leb(bytes, at + 1);
        let end = body + size as usize;
        if id == 7 {
            let (count, mut p) = leb(bytes, body);
            let mut names = vec![];
            for _ in 0..count {
                let (len, start) = leb(bytes, p);
                let stop = start + len as usize;
                names.push(String::from_utf8_lossy(&bytes[start..stop]).into_owned());
                // The kind (a byte), then the index.
                p = leb(bytes, stop + 1).1;
            }
            return names;
        }
        at = end;
    }
    vec![]
}

/// Filled once, the object serves debug and release builds: the program links it, prints what it
/// prints with the executor compiled in, and its module exports the turns the host drives.
#[test]
fn an_async_js_host_program_links_the_executor_s_object() {
    if let Some(missing) = wasm_tools::missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping the executor's object on {TARGET}");
        return;
    }
    wasm_tools::build_runtime(&repo(), TARGET);
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let off = run(dir, &[], &[("VELT_PREBUILT_HOOKS", "0")]);
    assert_eq!(text(&off.stdout), TASKS_OUT);
    assert!(!linked(&off), "{}", text(&off.stderr));
    let filled = run(dir, &[], &[("VELT_PREBUILT_HOOKS", "fill")]);
    assert_eq!(text(&filled.stdout), TASKS_OUT);
    for mode in [&[][..], &["--release"]] {
        let served = run(dir, mode, &[]);
        assert_eq!(text(&served.stdout), TASKS_OUT, "{mode:?}");
        assert!(linked(&served), "{mode:?}\n{}", text(&served.stderr));
        let wasm = std::fs::read(dir.join("target/velt/a.wasm")).unwrap();
        let names = exports(&wasm);
        for name in ["velt_turn", "velt_settle"] {
            assert!(
                names.iter().any(|n| n == name),
                "{mode:?}: {name} in {names:?}"
            );
        }
    }
}

/// With std read up front (`VELT_EAGER_STD=1`), a JS host's turns (sched_host.velt), which sema
/// demands for a JS host alone, are still served on demand, as the executor's modules are: the
/// program compiles the executor in and runs.
#[test]
fn an_async_js_host_program_runs_with_std_up_front() {
    if let Some(missing) = wasm_tools::missing_tools(TARGET, "node") {
        eprintln!("note: {missing} not available; skipping std up front on {TARGET}");
        return;
    }
    wasm_tools::build_runtime(&repo(), TARGET);
    let tmp = test_dir::TestDir::new();
    let eager = [("VELT_EAGER_STD", "1"), ("VELT_PREBUILT_HOOKS", "0")];
    let o = run(tmp.path(), &[], &eager);
    assert_eq!(text(&o.stdout), TASKS_OUT);
}
