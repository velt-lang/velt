//! A program whose task waits for a blocking job (a `readLine`) doesn't end (#4237,
//! std/lang/hooks/sched_end.velt `quiet`). Worker 0 looks whether the program can end: it read the
//! keep-alive references first, then the workers. A worker awake at that read, with no job
//! queued, could queue one and have its park word up when worker 0 looked at it, before it told
//! worker 0: the program ended with exit 0 and the rest of its input unread. That needed the two
//! to meet in a few instructions' window, longer when the worker had output to write (3% of the
//! runs of a program that echoes its lines, on a loaded machine); here both windows are held open
//! (`VELT_SCHED_HANDLE_PAUSE=end`, which only a counted run reads, sched_debug.velt) and a job is
//! held back past them, and every run ended early before the fix.

use std::io::Write;
use std::process::Stdio;

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

/// The spawned task runs on a worker of its own (`main` keeps worker 0 busy meanwhile) and
/// computes after each line, with its job done and no other queued, while worker 0 looks.
const SRC: &str = r#"
import { readLine } from "velt/process";

function busy(ms: number): void {
  const t0 = performance.now();
  while (performance.now() - t0 < ms) {}
}

async function count(): Promise<number> {
  let n = 0;
  while ((await readLine()) != null) {
    n++;
    busy(20);
  }
  return n;
}

async function main(): Promise<void> {
  const p = spawn(count());
  busy(100);
  const n = await p;
  console.log(n === 5 ? "ok" : `${n} lines`);
}
"#;

#[test]
fn a_pending_read_line_keeps_the_program_alive() {
    // Workers only start where `#sched-thread` has threads.
    if !cfg!(any(target_os = "macos", target_os = "linux", windows)) {
        return;
    }
    runtime_support::build_native_runtime(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let built = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o"])
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for threads in ["2", "4", "8"] {
        let mut child = command(&exe)
            .env("VELT_THREADS", threads)
            .env("VELT_RT_DEBUG_ALLOC", "1")
            .env("VELT_RC_STATS", "1")
            .env("VELT_SCHED_HANDLE_PAUSE", "end")
            .env_remove("VELT_RESCUE")
            .env_remove("VELT_SCHEDULER")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"1\n2\n3\n4\n5\n").unwrap();
        drop(stdin);
        let o = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(
            o.status.code() == Some(0) && out == "ok\n",
            "{threads} workers: exit {:?}, stdout {out:?}, stderr {err}",
            o.status.code()
        );
        let freed = err
            .split_whitespace()
            .find_map(|w| w.strip_prefix("blocks="))
            .and_then(|b| b.split_once('/'));
        assert!(
            freed.is_some_and(|(a, f)| a == f),
            "{threads} workers: {err}"
        );
    }
}
