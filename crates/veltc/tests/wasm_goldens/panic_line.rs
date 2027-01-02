//! A panic's line on WebAssembly (std/lang/hooks/panic_line_one.velt, `#panic-line`), apart from
//! wasm_goldens.rs (its size).

use super::own_build_dir;
use super::wasm_tools::{build_runtime, function_names, missing_tools, root};

/// A program that panics prints `panic: <msg> at <where>` on stderr, and its module links none of
/// the runtime's string building (the strbuf the line was built with): on one thread the line goes
/// out in three writes, so a WASI program that builds no string links none, though any C call with
/// a `Ptr` can panic there (its address must fit 32 bits). `--release`, whose module keeps the
/// functions' names with `-g` only, as a native program does.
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
    let build = |name: &str, flags: &[&str]| {
        let module = work.join(name);
        let built = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--release", "--target", target])
            .args(flags)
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
        std::fs::read(&module).expect("read the module")
    };
    let module = work.join("main.wasm");
    let bytes = build("main.wasm", &[]);
    let named = build("named.wasm", &["-g"]);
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
    assert_eq!(function_names(&bytes), None, "names without -g");
    let names = function_names(&named).expect("-g keeps the names");
    let has = |name: &str| names.iter().any(|n| n.contains(name));
    assert!(has("panicExit"), "{names:?}");
    assert!(
        !has("velt_hook_strbuf_new"),
        "the module links std's string building"
    );
}
