//! A shared promise whose original holder is handed to another task, listed on its own task while
//! it waits for good (#4153, std/lang/hooks/sched_share_listed.velt `open`). That holder's drop on
//! its task hands the original's proxy back, then sets `ORIG_GONE`, and frees the node and the hub
//! there if the roles are gone by then (sched_share.velt `holderDrop`). The promise's task gives
//! the proxy up and releases the last role meanwhile; the node must leave that task's list before
//! (sched_share_drop.velt `origStillOut`), or the other task drops a node still linked on it. The
//! window between the two steps of the drop is a few instructions; here it is held open for 50 ms
//! (`VELT_SCHED_HANDLE_PAUSE=origdrop`, which only a counted run reads, sched_debug.velt). Without
//! the unlist every run left blocks unfreed (prints `ok`, exits 0, but its counts don't balance),
//! which the test's balance check reports.

use std::path::{Path, PathBuf};

use no_window::command;

mod no_window;
mod rc_stats;
mod test_dir;

/// Workers only start where `#sched-thread` has threads (macOS, Linux and Windows).
fn has_threads() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// `src` built in `dir`: the executable.
fn build_std(dir: &Path, name: &str, src: &str) -> PathBuf {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let exe = dir.join(format!(
        "{name}_std{}",
        if cfg!(windows) { ".exe" } else { "" }
    ));
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    exe
}

/// Every block allocated was freed (`VELT_RC_STATS`'s `blocks=allocated/freed`, with the heap
/// strings: `rc_stats::balance`).
fn all_freed(err: &str) -> bool {
    rc_stats::balance(err).is_some_and(|(a, f)| a == f)
}

/// The original of a shared promise handed to another task, which drops it once it is found parked
/// for good, while the promise's task, also parked for good, gives up the original's proxy: run at
/// 1, 4 and 8 workers, counted, with the drop held between its two steps.
#[test]
fn an_original_dropped_on_its_task_finds_its_node_off_the_list() {
    if !has_threads() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "orig_drop", ORIG_DROP);
    let mut bad = Vec::new();
    for threads in ["1", "4", "8"] {
        for i in 0..3 {
            let o = command(&exe)
                .env("VELT_THREADS", threads)
                .env("VELT_DEBUG_ALLOC", "1")
                .env("VELT_RC_STATS", "1")
                .env("VELT_SCHED_HANDLE_PAUSE", "origdrop")
                .env_remove("VELT_RESCUE")
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
            let err = String::from_utf8_lossy(&o.stderr);
            if o.status.code() != Some(0) || out != "ok\n" || !all_freed(&err) {
                bad.push(format!(
                    "{threads} workers, run {i}: exit {:?}, stdout {out:?}, stderr {err}",
                    o.status.code()
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} runs went wrong:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

const ORIG_DROP: &str = r#"function never(): Promise<number> {
  return new Promise<number>((_res) => {});
}

async function one(p: Promise<number>): Promise<number> {
  return await p;
}

async function origOnly(): Promise<number> {
  const p = one(never());
  // timing: the promise waits for good before its original is handed over.
  await sleep(1);
  const q = p;
  void spawn(one(p));
  void q;
  return await never();
}

async function main() {
  for (let i = 0; i < 4; i++) {
    void spawn(origOnly());
  }
  // Every task is found parked for ever once `main` returns, each drop held 50 ms meanwhile.
  console.log("ok");
}
"#;
