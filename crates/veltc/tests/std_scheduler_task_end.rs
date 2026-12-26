//! The end of a task under the executor in Velt (std/lang/hooks/sched_run_done.velt `over`): what
//! the task leaves is dropped after its last poll, and the module lock that takes goes with it.
#![cfg(any(target_os = "macos", target_os = "linux"))]

use no_window::command;

mod no_window;
mod test_dir;

/// Garbage a promise left is collected once its task is over, between two polls: a
/// `[Symbol.dispose]` that uses module state takes the module lock there, and it goes with the
/// task's end. Kept, it stopped every other task that uses module state for good; a dispose that never
/// ran would leave the program waiting for its count, until the watchdog.
#[test]
fn a_dispose_at_a_tasks_end_that_uses_module_state_gives_the_lock_back() {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("disposes.velt");
    let src = r#"let closed = 0;
class Ring {
  me: Ring | null = null;
  [Symbol.dispose](): void { closed += 1; }
}
function make(): void { const r = new Ring(); r.me = r; }
async function late(): Promise<void> { await null; await null; make(); }
async function one(): Promise<number> { void late(); return 1; }
async function user(): Promise<number> {
  let n = 0;
  for (let i = 0; i < 300; i++) { n += await spawn(one()); }
  return n;
}
async function main(): Promise<void> {
  const ps: Promise<number>[] = [];
  for (let i = 0; i < 8; i++) { ps.push(spawn(user())); }
  let n = 0;
  for (const p of ps) { n += await p; }
  // A task's result is there before its end, where what it left is disposed.
  while (closed < n) { await new Promise<void>((r) => setTimeout(r, 1)); }
  console.log("done", n, closed);
}
await main();
"#;
    std::fs::write(&file, src).unwrap();
    let exe = dir.path().join("disposes");
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for run in 0..24 {
        let mut child = command(&exe)
            .env("VELT_THREADS", "8")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // A watchdog, not a synchronization: a lock nobody gives back hangs the program.
        let start = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed() > std::time::Duration::from_secs(60) {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("run {run}: still running after a minute");
            }
            std::thread::sleep(std::time::Duration::from_millis(5)); // timing: polls the child
        }
        let o = child.wait_with_output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout);
        assert_eq!(out, "done 2400 2400\n", "run {run}: {}", o.status);
    }
}
