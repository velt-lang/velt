//! A panic's line on WebAssembly (std/lang/hooks/panic_line_one.velt, `#panic-line`), apart from
//! wasm_goldens.rs (its size).

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};

/// A program that panics prints `panic: <msg> at <where>` on stderr, and its module links none of
/// the runtime's string building (the strbuf the line was built with): on one thread the line goes
/// out in three writes, so a WASI program that builds no string links none, though any C call with
/// a `Ptr` can panic there (its address must fit 32 bits). `--release`, whose module keeps the
/// functions' names.
#[test]
fn a_panic_on_webassembly_builds_no_string() {
    let (target, runner) = ("wasm32-wasip1", "wasmtime");
    if let Some(missing) = missing_tools(target, runner) {
        eprintln!("note: {missing} not available; skipping the panic's line on {target}");
        return;
    }
    let root = root();
    build_runtime(&root, target);
    let work = own_build_dir(&root, "golden-work-panic-line", target);
    std::fs::write(
        work.join("main.velt"),
        "console.log(\"before\");\npanic(\"boom\");\n",
    )
    .expect("write main.velt");
    let module = work.join("main.wasm");
    let built = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--target", target])
        .arg("main.velt")
        .arg("-o")
        .arg(&module)
        .current_dir(&work)
        .output()
        .expect("run velt");
    assert!(
        built.status.success(),
        "build exit {:?}\n{}",
        built.status,
        String::from_utf8_lossy(&built.stderr)
    );
    let bytes = std::fs::read(&module).expect("read main.wasm");
    let o = crate::no_window::command(runner)
        .arg("run")
        .arg(&module)
        .current_dir(&work)
        .output()
        .expect("run wasmtime");
    let _ = std::fs::remove_dir_all(&work);
    let stderr = String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n");
    assert_eq!(o.status.code(), Some(101), "exit {:?}\n{stderr}", o.status);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
        "before\n"
    );
    assert_eq!(stderr, "panic: boom at main.velt:2:1\n");
    let has = |name: &[u8]| bytes.windows(name.len()).any(|w| w == name);
    assert!(has(b"panicExit"), "the module keeps no function names");
    assert!(
        !has(b"velt_rt_strbuf_new"),
        "the module links the runtime's string building"
    );
}
