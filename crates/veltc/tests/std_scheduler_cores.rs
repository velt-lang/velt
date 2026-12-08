//! The default worker count of the executor in Velt's workers (std/lang/hooks/thread_posix.velt
//! `cores`, `#cpu-limit`): with `VELT_THREADS` unset, a program starts one worker per core it may
//! use, not one per online core (#4562). Linux only: macOS has no affinity masks, and Windows'
//! affinity mask and job cap are read by std/lang/hooks/thread_win32.velt (its job cap's parsing is
//! in std/lang/hooks/cpu_quota.test.velt).
#![cfg(target_os = "linux")]

use std::os::unix::process::CommandExt;
use std::path::Path;

use no_window::command;

mod no_window;
mod runtime_support;
mod test_dir;

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// A process pinned to one core (`taskset -c 0`, `docker --cpuset-cpus`) gets 1 worker, to two
/// cores 2, not the machine's online cores (std/lang/hooks/cpu_limit_linux.velt; a 4-core taskset
/// got 12 workers and paid 46% more CPU per message). Its cgroup quota's parsing is in
/// std/lang/hooks/cpu_quota.test.velt.
#[test]
fn the_default_worker_count_is_the_cores_the_process_may_use() {
    runtime_support::build_native_runtime(manifest());
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("cores.velt");
    std::fs::write(
        &file,
        "import { workerCount } from \"velt/task\";\n\nfunction main() {\n  console.log(workerCount());\n}\n",
    )
    .unwrap();
    let exe = dir.path().join("cores");
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(&file)
        .arg("-o")
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let online = std::thread::available_parallelism().map_or(1, |n| n.get());
    for cores in [1usize, 2] {
        if cores > online {
            continue;
        }
        let mut cmd = command(&exe);
        cmd.env_remove("VELT_THREADS");
        // SAFETY: only an affinity call between fork and exec.
        unsafe {
            cmd.pre_exec(move || {
                let mut set: libc::cpu_set_t = std::mem::zeroed();
                for c in 0..cores {
                    libc::CPU_SET(c, &mut set);
                }
                libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
                Ok(())
            });
        }
        let o = cmd.output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            format!("{cores}\n"),
            "pinned to {cores} core(s): {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}
