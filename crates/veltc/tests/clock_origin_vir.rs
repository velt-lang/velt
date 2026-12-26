//! The process statics only the executor's prebuilt object reads (velt_common
//! `std_hooks/prebuilt.rs` `shares_static`): `performance.now()`'s origin, the environment's lock
//! and own-variable bits and the off-task hub's link are the program's words under their symbols
//! only in a build that may link that object: on WebAssembly, and natively a debug build. A native
//! release build keeps each an internal static atomic, and a program that reads none has none: its
//! VIR is as it was before the object.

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
        .env("VELT_PREBUILT_HOOKS", "0")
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
fn a_release_program_has_no_word_of_the_clock_origin_under_its_symbol() {
    let clock = vir("console.log(performance.now() >= 0);\n", &["--release"]);
    assert!(!clock.contains(SYMBOL), "{clock}");
    for mode in [&[][..], &["--release"]] {
        let hello = vir("console.log(\"hello\");\n", mode);
        assert!(!hello.contains(SYMBOL), "{hello}");
    }
}

/// A native debug build shares the word with the executor's object, whether it finds one or not.
#[test]
fn a_debug_program_exports_the_clock_origin() {
    let clock = vir("console.log(performance.now() >= 0);\n", &[]);
    assert!(clock.contains(SYMBOL), "{clock}");
}

#[test]
fn a_webassembly_program_exports_the_clock_origin() {
    let clock = vir(
        "console.log(performance.now() >= 0);\n",
        &["--target", "wasm32-wasip1"],
    );
    assert!(clock.contains(SYMBOL), "{clock}");
}

/// The other process statics only the executor's object shares (`EXECUTOR_STATICS`):
/// the environment's lock and own-variable bits, and the off-task hub's link.
const EXECUTOR_ONLY: [&str; 3] = [
    "velt_process_env_lock",
    "velt_process_env_own",
    "velt_process_share_off_link",
];

/// Reads and sets a variable, and shares a promise off any task.
const ENV_AND_SHARE: &str = "import { setEnv } from \"velt/process\";\nsetEnv(\"A\", \"1\");\nconsole.log(process.env.A);\nconst p = Promise.resolve(1);\nconst q = p;\nq.then((v) => console.log(v));\n";

#[test]
fn a_release_program_exports_none_of_the_executor_s_statics() {
    for src in [ENV_AND_SHARE, "console.log(\"hello\");\n"] {
        let v = vir(src, &["--release"]);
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

/// Natively the environment's lock and own-variable bits are 32-bit words, as before the object
/// (`ENV_LOCK`, `ENV_OWN`, std/lang/hooks/process_statics.velt): setting a variable takes the lock
/// with a 32-bit compare-exchange (POSIX; Windows' environment has no lock of std's) and marks the
/// variable the program's own with a 32-bit `or`.
#[test]
fn a_native_program_s_environment_words_are_32_bit() {
    // The calls outside std's checking allocator (a build that links a debug runtime), whose
    // lock is a word of its own (std/lang/hooks/heap_check_state.velt).
    let v: String = vir(ENV_AND_SHARE, &[])
        .split("\nfn#")
        .filter(|f| !f.lines().next().unwrap_or_default().contains("heap__check"))
        .flat_map(|f| f.lines().filter(|l| l.contains(" call ")))
        .collect::<Vec<_>>()
        .join("\n");
    let mut widths = vec![("velt_atomic_or_32_acqrel", "velt_atomic_or_64_acqrel")];
    if !cfg!(windows) {
        widths.push(("velt_atomic_cas_32_acq_rlx", "velt_atomic_cas_64_acq_rlx"));
    }
    for (narrow, wide) in widths {
        assert!(v.contains(narrow), "{narrow} not in\n{v}");
        assert!(!v.contains(wide), "{wide} in\n{v}");
    }
}

/// In a build that may link the executor's object its hooks are entry points, which no call site
/// is passed to (velt_vir `track_caller`), whether the build finds the object or not: an async
/// debug program's VIR (bench/async/channel_pipeline.velt) has the
/// plain function of the hooks it calls (`schedTransfer`'s, whose code may stop) and no
/// caller-tracking instance (`_LA`), as it had before native builds linked the object.
#[test]
fn the_executor_s_hooks_track_no_caller_in_a_debug_build() {
    use velt_common::std_hooks::{prebuilt, HOOKS};
    let src = include_str!("../../../bench/async/channel_pipeline.velt");
    let v = vir(src, &[]);
    let hooks: Vec<String> = (HOOKS.iter())
        .filter(|h| h.prebuilt && prebuilt::object_of(h.module_entry, true) == prebuilt::EXECUTOR)
        .map(|h| velt_vir::mangle::mangle(&h.qualified()))
        .collect();
    let tracked: Vec<&String> = (hooks.iter())
        .filter(|h| v.contains(&format!("{h}_LA(")))
        .collect();
    assert!(tracked.is_empty(), "tracked: {tracked:?}");
    let plain = |h: &String| v.contains(&format!("{h}("));
    assert!(hooks.iter().any(plain), "no executor hook in the program");
}
