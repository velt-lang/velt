//! `performance.now()`'s origin (std/lang/hooks/process_statics.velt `CLOCK_ORIGIN`) is a process
//! static, the program's word under its symbol, only on WebAssembly, where the executor's
//! prebuilt object reads it (velt_common `std_hooks/prebuilt.rs` `shares_static`). A native
//! program keeps it an internal static atomic, and one that reads no clock has none: native VIR
//! is as it was before the object.

mod no_window;
mod test_dir;

const SYMBOL: &str = "velt_process_clock_origin";

/// `velt build main.velt --emit vir` of `src`, with `args` added.
fn vir(src: &str, args: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_native_program_has_no_word_of_the_clock_origin_under_its_symbol() {
    let clock = vir("console.log(performance.now() >= 0);\n", &[]);
    assert!(!clock.contains(SYMBOL), "{clock}");
    let hello = vir("console.log(\"hello\");\n", &[]);
    assert!(!hello.contains(SYMBOL), "{hello}");
}

#[test]
fn a_webassembly_program_exports_the_clock_origin() {
    let clock = vir(
        "console.log(performance.now() >= 0);\n",
        &["--target", "wasm32-wasip1"],
    );
    assert!(clock.contains(SYMBOL), "{clock}");
}
