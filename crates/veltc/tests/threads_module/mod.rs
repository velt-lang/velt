//! The programs of tests/wasm_threads/ as WebAssembly modules of several threads, for the tests that
//! run them under node (tests/wasm_threads.rs) and in a browser
//! (tests/wasm_goldens/threads_in_a_browser.rs).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{no_window, wasm_tools, work_dir};

const TARGET: &str = "wasm32-unknown-unknown-threads";

/// `name` of tests/wasm_threads/ built with `flags`, and with another std than the repository's if one
/// is given: its module, with the glue beside it. `None` where a tool is missing (tests/missing_tool
/// says whether that is a failure).
pub fn module_with(name: &str, flags: &[&str], std: Option<&Path>) -> Option<PathBuf> {
    build(name, flags, std, TARGET)
}

/// The same harness also exercises the glue of a program without workers.
pub fn build(name: &str, flags: &[&str], std: Option<&Path>, target: &str) -> Option<PathBuf> {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping {name}");
        return None;
    }
    let root = wasm_tools::root();
    // The runtime of the one-thread builds serves these too.
    wasm_tools::build_runtime(&root, "wasm32-unknown-unknown");
    // One of this call's own: another test may run the same program, and clears its directory.
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let dir = work_dir::work_dir(&root, "wasm-threads").join(format!(
        "{name}{}-{}-{}",
        flags.concat(),
        std::process::id(),
        CALLS.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("work dir");
    let module = dir.join(format!("{name}.wasm"));
    // The program with the scripts beside it.
    wasm_tools::copy_dir(&root.join("crates/veltc/tests/wasm_threads"), &dir);
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .current_dir(&dir)
        .envs(std.map(|std| ("VELT_STD", std)))
        .args(["build", "--target", target])
        .args(flags)
        .arg(format!("{name}.velt"))
        .arg("-o")
        .arg(&module)
        .output()
        .expect("run velt");
    assert!(
        built.status.success(),
        "{name}:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    Some(module)
}

/// A copy of std whose `velt/task` also exports `names` of tests/wasm_threads/`probe`.velt, which
/// does what only std can.
pub fn std_with(probe: &str, names: &str) -> PathBuf {
    let root = wasm_tools::root();
    let std = work_dir::work_dir(&root, "wasm-threads")
        .join(format!("std-{probe}-{}", std::process::id()));
    wasm_tools::copy_dir(&root.join("std"), &std);
    let from = root.join(format!("crates/veltc/tests/wasm_threads/{probe}.velt"));
    std::fs::copy(from, std.join(format!("task/{probe}.velt"))).expect("the probe");
    let index = std.join("task/index.velt");
    let text = std::fs::read_to_string(&index).expect("std/task/index.velt");
    let text = format!("{text}export {{ {names} }} from \"./{probe}\";\n");
    std::fs::write(&index, text).expect("std/task/index.velt");
    std
}
