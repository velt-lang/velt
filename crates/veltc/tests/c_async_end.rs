//! An async C call's closure, with the arguments it owns, is dropped on the pool's thread before
//! the call's end is counted (std/ffi/native_pool.velt `runNext`, #2187 step 6). The count is what
//! the program's end waits for: once it falls, `main`'s end may read the block counts. The pool's
//! thread used to drop the closure after counting the end, so a `CString` argument was sometimes
//! freed after that read (intermittently, under load: `leak: 46 blocks and heap strings
//! allocated, 41 freed`). Here the pool's thread is held for 200 ms right after the count
//! (`VELT_SCHED_HANDLE_PAUSE=end`, which only a counted run reads), so that order leaked in every
//! run.

use no_window::command;

mod no_window;
mod rc_stats;
mod test_dir;

const PACKAGE: &str = r#"import type { Package } from "velt/package";

export const pkg: Package = {
  name: "c-async-end",
  version: "0.1.0",
  native: { c: { c: { unchecked: true } } },
};
"#;

/// `main` awaits one call, whose closure owns a `CString`, and returns at once.
const SRC: &str = r#"import { CString } from "velt/ffi";

declare c("c") async function strlen(s: CString): usize;

async function main() {
  // SAFETY: `strlen` reads the NUL-terminated copy, which the call owns until C returns.
  const n = await unsafe { strlen(new CString("held until C returns")) };
  console.log(n);
}
"#;

#[test]
fn an_async_c_call_frees_its_arguments_before_the_program_can_end() {
    // Pool threads start only where `#sched-thread` has threads.
    if !cfg!(any(target_os = "macos", target_os = "linux", windows)) {
        return;
    }
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("package.velt"), PACKAGE).unwrap();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let built = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o"])
        .arg(&exe)
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for threads in ["1", "2", "4"] {
        let o = command(&exe)
            .env("VELT_THREADS", threads)
            .env("VELT_RT_DEBUG_ALLOC", "1")
            .env("VELT_RC_STATS", "1")
            .env("VELT_SCHED_HANDLE_PAUSE", "end")
            .env_remove("VELT_RESCUE")
            .env_remove("VELT_SCHEDULER")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(
            o.status.code() == Some(0) && out == "20\n",
            "{threads} workers: exit {:?}, stdout {out:?}, stderr {err}",
            o.status.code()
        );
        // Blocks and heap strings together (`rc_stats::balance`).
        let freed = rc_stats::balance(&err);
        assert!(
            freed.is_some_and(|(a, f)| a == f),
            "{threads} workers: {err}"
        );
    }
}
