//! The executor's prebuilt object on WebAssembly (velt_common `std_hooks/prebuilt.rs`
//! `EXECUTOR`) for the WebAssembly goldens: an async program links it once the build cache or the
//! toolchain holds it, as a user's does after `velt cache warm` or with an installed toolchain,
//! so the goldens fill it first, and half the files of each wasm32-wasip1 shard and of the browser
//! goldens link it ([`env`]); the other half compile the executor into each program, as a build
//! does before the cache holds the object. With a cold cache only (as on CI) a program the object runs wrong would pass (an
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

/// The targets whose object this process filled.
static FILLED: Mutex<Vec<String>> = Mutex::new(vec![]);

/// The runtime for `target` built ([`crate::wasm_tools::build_runtime`]) and the executor's
/// object for it in the build cache the goldens' builds use (the environment's), once per process
/// and target: one build that stores it (`VELT_PREBUILT_HOOKS=fill`), for debug and release
/// builds alike.
pub fn ready(root: &Path, target: &str) {
    crate::wasm_tools::build_runtime(root, target);
    let mut filled = FILLED.lock().unwrap_or_else(|e| e.into_inner());
    if filled.iter().any(|t| t == target) {
        return;
    }
    let dir = crate::work_dir::work_dir(root, "golden-work-wasi")
        .join(format!("executor-object-{target}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("executor object dir");
    std::fs::write(dir.join("fill.velt"), PROGRAM).expect("fill.velt");
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--target", target, "fill.velt"])
        .current_dir(&dir)
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .expect("run velt");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        o.status.success(),
        "filling the executor's object for {target} failed:\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    filled.push(target.to_string());
}

/// The variables of the `k`-th file of a wasm32-wasip1 shard or of the browser goldens: every
/// other one compiles the executor into the program (`VELT_PREBUILT_HOOKS=0`), as a build does
/// before the cache holds the object, so both ways run in every shard. (When whole shards took one
/// way each, the ones compiling the executor in took 1.5 to 2.5 times as long.)
pub fn env(k: usize) -> &'static [(&'static str, &'static str)] {
    match k % 2 {
        0 => &[],
        _ => &[("VELT_PREBUILT_HOOKS", "0")],
    }
}
