//! The process statics only the executor's prebuilt object on WebAssembly reads (velt_common
//! `std_hooks/prebuilt.rs` `shares_static`): `performance.now()`'s origin, the environment's lock
//! and own-variable bits and the off-task hub's link are the program's words under their symbols
//! only on WebAssembly. A native program keeps each an internal static atomic, and one that reads
//! none has none: native VIR is as it was before the object.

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

/// The other process statics only the executor's object on WebAssembly shares (`WASM_STATICS`):
/// the environment's lock and own-variable bits, and the off-task hub's link.
const EXECUTOR_ONLY: [&str; 3] = [
    "velt_process_env_lock",
    "velt_process_env_own",
    "velt_process_share_off_link",
];

/// Reads and sets a variable, and shares a promise off any task.
const ENV_AND_SHARE: &str = "process.env.A = \"1\";\nconsole.log(process.env.A);\nconst p = Promise.resolve(1);\nconst q = p;\nq.then((v) => console.log(v));\n";

#[test]
fn a_native_program_exports_none_of_the_executor_s_statics() {
    for src in [ENV_AND_SHARE, "console.log(\"hello\");\n"] {
        let v = vir(src, &[]);
        for symbol in EXECUTOR_ONLY {
            assert!(!v.contains(symbol), "{symbol} in\n{v}");
        }
    }
}

#[test]
fn a_webassembly_program_exports_the_executor_s_statics() {
    let v = vir(ENV_AND_SHARE, &["--target", "wasm32-wasip1"]);
    for symbol in EXECUTOR_ONLY {
        assert!(v.contains(symbol), "{symbol} not in\n{v}");
    }
}
