//! A child process on Windows is counted until its exit is dealt with to the end
//! (std/process/child/exit_win32.velt). A system thread gives the exit to the task that waits for
//! it, then drops what it held; the program could end in between, and its block counts
//! (`VELT_RC_STATS=1`) then missed two blocks (once in many runs of the golden
//! `any_held_promises_io`). Here the thread is held there (`VELT_SCHED_HANDLE_PAUSE=exited`, which
//! only a counted run reads, sched_debug.velt), and every run missed them before the mend.

#![cfg(windows)]

use no_window::command;

mod no_window;
mod rc_stats;
mod test_dir;

const SRC: &str = r#"
import { argv } from "velt/process";
import { exec } from "velt/process/child";

async function main(): Promise<void> {
  if (argv().length > 1) {
    return;
  }
  const child = await exec(argv()[0]!.clone(), ["child"]);
  console.log(child.code);
}

main();
"#;

#[test]
fn a_program_ends_after_its_childs_exit_is_dealt_with() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let exe = dir.path().join("main.exe");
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
    for threads in ["1", "4"] {
        let o = command(&exe)
            .env("VELT_THREADS", threads)
            .env("VELT_RC_STATS", "1")
            .env("VELT_SCHED_HANDLE_PAUSE", "exited")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{threads} workers: {err}");
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "0");
        let (made, freed) = rc_stats::last_report(&err)
            .and_then(rc_stats::balance)
            .unwrap_or_else(|| panic!("no counts: {err}"));
        assert_eq!(made, freed, "{threads} workers: {err}");
    }
}
