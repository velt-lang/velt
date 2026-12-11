//! How soon the executor in Velt rescues a poll that runs on at the only worker
//! (std/lang/hooks/sched_monitor.velt, sched_monitor_lazy.velt): a bound in wall-clock time, with
//! what a loaded machine adds to it taken off. The rescue's other checks (blocks freed, output
//! order, the hand-over racing worker 0's operations) are std_scheduler_rescue.rs's.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Workers only start where `#sched-thread` has threads (macOS, Linux and Windows).
fn has_threads() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// `src` built with `VELT_SCHEDULER=std` in `dir`: the executable.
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
        .env("VELT_SCHEDULER", "std")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    exe
}

/// What one run printed: its exit code, stdout and stderr.
struct Run {
    code: i32,
    out: String,
    err: String,
}

/// Runs `exe` with `threads` workers and the rescue on, as std_scheduler_rescue.rs runs its
/// programs (the checking allocator and the counts on too).
fn run(exe: &Path, threads: &str) -> Run {
    let o = command(exe)
        .env("VELT_THREADS", threads)
        .env("VELT_RT_DEBUG_ALLOC", "1")
        .env("VELT_RC_STATS", "1")
        .env("VELT_RESCUE_STATS", "1")
        .env("VELT_RESCUE", "1")
        .env_remove("VELT_SCHEDULER")
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    Run {
        code: o.status.code().unwrap_or(-1),
        out: text(&o.stdout),
        err: text(&o.stderr),
    }
}

/// The timed wakes on the way from a poll's start to its rescue, each of which the OS may serve
/// late on a loaded machine: two of the monitor's long naps (`LAZY_NAP`), about three ticks, and
/// the spare's start (std/lang/hooks/sched_monitor.velt).
const RESCUE_WAKES: u64 = 6;

/// Runs `f` while a thread of this process sleeps 1 ms at a time: `f`'s result and how much later
/// than asked those sleeps woke, the median in whole milliseconds (rounded up). Idle that is 0 or
/// 1; on a machine whose cores all run something it is what each of the monitor's waits costs
/// besides its own length.
fn with_wake_lag<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let stop = Arc::new(AtomicBool::new(false));
    let probe = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut lags = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                std::thread::sleep(Duration::from_millis(1));
                lags.push(t.elapsed().saturating_sub(Duration::from_millis(1)));
            }
            lags
        })
    };
    let r = f();
    stop.store(true, Ordering::Relaxed);
    let mut lags = probe.join().unwrap();
    lags.sort();
    let median = lags.get(lags.len() / 2).copied().unwrap_or_default();
    (r, median.as_micros().div_ceil(1000) as u64)
}

/// A poll that runs on at the only worker is rescued soon: a task queued behind it runs on a spare
/// within 20 ms of the poll's start (at worst about 9 ms of naps and ticks; 100 ms on Windows).
/// What a loaded machine adds is taken off: each of the [`RESCUE_WAKES`] waits may wake as late as
/// a 1 ms sleep of the test's own woke meanwhile ([`with_wake_lag`]), up to twice the bound, so
/// the test holds the monitor's own latency, not the OS's, to the bound. The best of 5 runs is
/// compared; every run must be rescued at all.
#[test]
fn a_spinning_poll_on_the_only_worker_is_rescued_within_20_ms() {
    if !has_threads() {
        return;
    }
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let exe = build_std(dir.path(), "delay", DELAY);
    // Windows ends a timed wait at a tick of the system timer, 15.6 ms by default; std asks for
    // 1 ms (#2896, std/lang/hooks/wait_win32.velt `fineTimers`), which a desktop honours (6 ms
    // at best), but a CI runner's virtual machine did not (35 ms).
    let limit: u64 = if cfg!(windows) { 100 } else { 20 };
    let mut best = u64::MAX;
    let mut seen = Vec::new();
    for i in 0..5 {
        let (r, lag) = with_wake_lag(|| run(&exe, "1"));
        let what = format!("delay, run {i}");
        assert_eq!(r.code, 0, "{what}: {}{}", r.out, r.err);
        let ms: u64 = r
            .out
            .strip_prefix("rescued after ")
            .and_then(|s| s.strip_suffix(" ms\n"))
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| panic!("{what}: {}{}", r.out, r.err));
        // At most twice the bound comes off, so no load hides a rescue three times too slow.
        best = best.min(ms.saturating_sub((RESCUE_WAKES * lag).min(2 * limit)));
        seen.push(format!("{ms} ms (wake lag {lag} ms)"));
    }
    assert!(
        best <= limit,
        "the rescue took {best} ms at best, the wake lag taken off (at most {limit}): {}",
        seen.join(", ")
    );
}

/// The program of [`a_spinning_poll_on_the_only_worker_is_rescued_within_20_ms`].
const DELAY: &str = r#"const MARKED = new Atomic<i64>(0);

async function marker(): Promise<void> {
  MARKED.store(Date.now() as i64);
}

async function main() {
  // The monitor sees worker 0 idle first: the poll below starts from its lazy watch.
  await sleep(20);
  const m = spawn(marker());
  const start = Date.now() as i64;
  while (MARKED.load() == 0) {}
  console.log(`rescued after ${MARKED.load() - start} ms`);
  await m;
}
"#;
