//! Standard output under WASI is std's writer (std/lang/hooks/out_native.velt over out_wasi.velt,
//! #2196 F1), apart from wasm_goldens.rs (its size).

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};

/// 20,000 lines (some 190 KB: the buffer fills and goes out several times), a line to stderr, one
/// more line, both streams into one file: stdout is buffered and flushed when full, before the
/// stderr write and at the exit, so every line comes in order, `err` after the 20,000 lines and
/// before `last`. Debug and `--release`.
#[test]
fn wasi_stdout_is_std_writer() {
    let (target, runner) = ("wasm32-wasip1", "wasmtime");
    if let Some(missing) = missing_tools(target, runner) {
        eprintln!("note: {missing} not available; skipping std's writer on {target}");
        return;
    }
    let root = root();
    build_runtime(&root, target);
    let src = "function main() {\n  for (let i = 0; i < 20000; i++) {\n    console.log(\"line \" + i);\n  }\n  console.error(\"err\");\n  console.log(\"last\");\n}\n";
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
        let both = work.join("out.txt");
        let file = std::fs::File::create(&both).expect("create out.txt");
        let o = crate::no_window::command("wasmtime")
            .arg("run")
            .arg(&module)
            .current_dir(&work)
            .stdout(file.try_clone().expect("clone out.txt"))
            .stderr(file)
            .output()
            .expect("run wasmtime");
        let out = std::fs::read_to_string(&both).expect("read out.txt");
        let _ = std::fs::remove_dir_all(&work);
        assert!(o.status.success(), "{mode}: exit {:?}\n{out}", o.status);
        let out = out.replace("\r\n", "\n");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 20002, "{mode}");
        for (i, line) in lines[..20000].iter().enumerate() {
            assert_eq!(*line, format!("line {i}"), "{mode}: line {i}");
        }
        assert_eq!(lines[20000], "err", "{mode}");
        assert_eq!(lines[20001], "last", "{mode}");
    }
}
