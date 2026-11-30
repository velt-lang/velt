//! The executor's prebuilt object on wasm32-wasip1 (velt_common `std_hooks/prebuilt.rs`
//! `EXECUTOR`) for the WebAssembly goldens: an async program links it once the build cache or the
//! toolchain holds it, as a user's does after `velt cache warm` or with an installed toolchain,
//! so the goldens fill it first, and half the wasm32-wasip1 shards link it ([`env`]); the other
//! half compile the executor into each program, as a build does before the cache holds the
//! object. With a cold cache only (as on CI) a program the object runs wrong would pass (an
//! object compiled without Node's timer order never fired a timer).
//! tests/prebuilt_executor_wasm.rs checks both ways.

use std::path::Path;
use std::sync::Mutex;

/// A program reaching every hook of the executor the object serves: tasks, a timer, a microtask.
const PROGRAM: &str = r#"async function main() {
  await new Promise<void>((resolve) => {
    setTimeout(() => resolve(), 1);
  });
  queueMicrotask(() => console.log("filled"));
  await Promise.resolve();
}
"#;

static FILLED: Mutex<bool> = Mutex::new(false);

/// The wasm32-wasip1 runtime built ([`crate::wasm_tools::build_runtime`]) and the executor's
/// object in the build cache the goldens' builds use (the environment's), once per process: one
/// build that stores it (`VELT_PREBUILT_HOOKS=fill`), for debug and release builds alike.
pub fn ready(root: &Path) {
    crate::wasm_tools::build_runtime(root, "wasm32-wasip1");
    let mut filled = FILLED.lock().unwrap_or_else(|e| e.into_inner());
    if *filled {
        return;
    }
    let dir = crate::work_dir::work_dir(root, "golden-work-wasi")
        .join(format!("executor-object-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("executor object dir");
    std::fs::write(dir.join("fill.velt"), PROGRAM).expect("fill.velt");
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--target", "wasm32-wasip1", "fill.velt"])
        .current_dir(&dir)
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .expect("run velt");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        o.status.success(),
        "filling the executor's object failed:\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    *filled = true;
}

/// The variables of shard `shard` of the wasm32-wasip1 goldens: every other one compiles the
/// executor into each program (`VELT_PREBUILT_HOOKS=0`), as a build does before the cache holds
/// the object, so both ways run every CI build.
pub fn env(shard: usize) -> &'static [(&'static str, &'static str)] {
    match shard % 2 {
        0 => &[],
        _ => &[("VELT_PREBUILT_HOOKS", "0")],
    }
}
