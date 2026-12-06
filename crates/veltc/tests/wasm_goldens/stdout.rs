//! Standard output under WASI is std's writer (std/lang/hooks/out_native.velt over out_wasi.velt,
//! #2196 F1), apart from wasm_goldens.rs (its size).

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};

/// 2,000 lines, a line to stderr, one more line: stdout is buffered in large blocks and flushed
/// before the stderr write and at the exit, so its writes are few, which std's writer counts
/// (`VELT_STDOUT_STATS=1`: `stdout stats: writes=<n>` on stderr at the exit; the runtime's writer
/// had no such count). Debug and `--release`.
#[test]
fn wasi_stdout_is_std_writer() {
    let (target, runner) = ("wasm32-wasip1", "wasmtime");
    if let Some(missing) = missing_tools(target, runner) {
        eprintln!("note: {missing} not available; skipping std's writer on {target}");
        return;
    }
    let root = root();
    build_runtime(&root, target);
    let src = "function main() {\n  for (let i = 0; i < 2000; i++) {\n    console.log(\"line \" + i);\n  }\n  console.error(\"err\");\n  console.log(\"last\");\n}\n";
    for mode in [None, Some("--release")] {
        let work = own_build_dir(&root, "golden-work-stdout-wasi", target);
        let main = work.join("main.velt");
        std::fs::write(&main, src).expect("write main.velt");
        let module = work.join("main.wasm");
        let built = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--target", target])
            .args(mode)
            .arg(&main)
            .arg("-o")
            .arg(&module)
            .current_dir(&work)
            .output()
            .expect("run velt");
        let mode = mode.unwrap_or("debug");
        assert!(
            built.status.success(),
            "{mode}: build exit {:?}\n{}",
            built.status,
            String::from_utf8_lossy(&built.stderr)
        );
        let o = crate::no_window::command("wasmtime")
            .args(["run", "--env", "VELT_STDOUT_STATS=1"])
            .arg(&module)
            .current_dir(&work)
            .output()
            .expect("run wasmtime");
        let _ = std::fs::remove_dir_all(&work);
        let stderr = String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n");
        assert!(o.status.success(), "{mode}: exit {:?}\n{stderr}", o.status);
        let stdout = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        let lines: Vec<&str> = stdout.lines().collect();
        assert_eq!(lines.len(), 2001, "{mode}");
        assert_eq!(lines[1999], "line 1999", "{mode}");
        assert_eq!(lines[2000], "last", "{mode}");
        let writes: u64 = stderr
            .strip_prefix("err\nstdout stats: writes=")
            .and_then(|rest| rest.trim_end().parse().ok())
            .unwrap_or_else(|| panic!("{mode}: no `stdout stats` line after `err`:\n{stderr}"));
        // The lines before `err` (about 21 KB), then `last` at the exit.
        assert!(writes <= 3, "{mode}: {writes} writes to stdout");
    }
}
