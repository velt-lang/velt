//! Module constants that pure std calls initialize are the same whether the build links the
//! prebuilt hooks' objects or compiles their modules, and under `velt dev`: a value a `with`
//! callback may read (velt_sema `body/pure_hooks.rs`, velt_common `std_hooks/prebuilt.rs` and
//! `pure_std.rs`).

use std::path::Path;
use std::process::Output;

mod no_window;
// The `velt dev` session only: its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;

/// A constant a pure hook initializes (`padStart`), read under a lock: a value evaluated at each
/// use, which a `with` callback may read, where module state is refused there.
const PAD_UNDER_LOCK: &str = r#"const pad = "7".padStart(3, "0");
const trimmed = "  y  ".trim();

class T {
  n: i64 = 0;
}

function main() {
  const m = shared(new Mutex<T>(new T()));
  m.with((v) => {
    v.n += pad.length + trimmed.length;
  });
  console.log(m.with((v) => v.n), pad, trimmed);
}
"#;

/// `velt build main.velt -o <out>` of `src` in `dir`, with the build cache `dir/cache`, its
/// hook objects as `hooks` says (`VELT_PREBUILT_HOOKS`, the default where `None`).
fn build(dir: &Path, src: &str, out: &str, hooks: Option<&str>) -> Output {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "-o", out])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_STD_OBJECT_STATS", "1")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS");
    if let Some(h) = hooks {
        cmd.env("VELT_PREBUILT_HOOKS", h);
    }
    cmd.output().unwrap()
}

fn run(dir: &Path, out: &str) -> String {
    let exe = dir.join(format!("{out}{}", std::env::consts::EXE_SUFFIX));
    let o = no_window::command(&exe).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// A program whose `with` callback reads constants that `padStart` and `trim` initialize builds
/// and prints the same with the string modules compiled in and with their objects linked: the
/// objects' entries were external functions, so the constants were module state, and the
/// callback was refused (it "may use module state").
#[test]
fn constants_of_pure_hooks_build_alike_with_the_objects() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let filled = build(dir, PAD_UNDER_LOCK, "filled", Some("fill"));
    assert!(
        filled.status.success(),
        "{}",
        String::from_utf8_lossy(&filled.stderr)
    );
    let linked = build(dir, PAD_UNDER_LOCK, "linked", None);
    let err = String::from_utf8_lossy(&linked.stderr);
    assert!(linked.status.success(), "{err}");
    assert!(err.contains("std/lang/string/fill: object found"), "{err}");
    let want = "4 007 y\n";
    assert_eq!(run(dir, "filled"), want);
    assert_eq!(run(dir, "linked"), want);
}

/// Constants that std functions marked pure initialize (velt_common `pure_std.rs`), read under a
/// lock: `toFixed` with digits it accepts, on an `f64` and an `f32`, and `localeCompare`.
const STD_UNDER_LOCK: &str = r#"const fixed = (12.5).toFixed(2);
const fixedF32 = (0.5 as f32).toFixed(3);
const order = "b".localeCompare("a");

class T {
  n: i64 = 0;
}

function main() {
  const m = shared(new Mutex<T>(new T()));
  m.with((v) => {
    v.n += fixed.length + fixedF32.length;
    if (order > 0) {
      v.n += 1;
    }
  });
  console.log(m.with((v) => v.n), fixed, fixedF32, order);
}
"#;
const STD_UNDER_LOCK_OUT: &str = "11 12.50 0.500 1\n";

/// [`STD_UNDER_LOCK`] builds and prints the same with the hook modules compiled in, filling the
/// cache, and with the objects linked: the walk of `toFixed` and `localeCompare` refused their
/// loops, a raw-memory read and an extern, so the constants were module state, and the callback
/// was refused (#4894).
#[test]
fn constants_of_pure_std_calls_build_in_every_mode() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    for (out, hooks) in [
        ("off", Some("0")),
        ("filled", Some("fill")),
        ("linked", None),
    ] {
        let o = build(dir, STD_UNDER_LOCK, out, hooks);
        assert!(
            o.status.success(),
            "{out}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(run(dir, out), STD_UNDER_LOCK_OUT, "{out}");
    }
}

/// [`STD_UNDER_LOCK`] under `velt dev`, whose JIT program loads the hook library.
#[test]
fn constants_of_pure_std_calls_run_under_velt_dev() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), STD_UNDER_LOCK).unwrap();
    let filled = build(dir, STD_UNDER_LOCK, "filled", Some("fill"));
    assert!(
        filled.status.success(),
        "{}",
        String::from_utf8_lossy(&filled.stderr)
    );
    let cache = dir.join("cache").display().to_string();
    let env = [("VELT_BUILD_CACHE", cache.as_str())];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    dev.wait_stdout(Default::default(), STD_UNDER_LOCK_OUT.trim_end())
        .unwrap_or_else(|e| panic!("{e}\n{}", dev.transcript()));
    // The start found the hook objects the build filled but no library of them: it links one in a
    // process of its own, which outlives `velt dev` and stores the library in the build cache, in
    // `dir` (driver/std_cache/prebuilt_jit.rs `link_in_background`). Waited for: a link still
    // writing there while the directory is removed fails the removal (#5269).
    dev.wait_stderr_any(
        Default::default(),
        &["hook library is linked", "hook library: its link failed"],
    )
    .unwrap_or_else(|e| panic!("{e}\n{}", dev.transcript()));
}

/// `toFixed(200)`, whose `RangeError` Node throws as the module starts, stays module state in
/// every mode, called by the constant's initializer or inside a function it calls, on an `f64`
/// and an `f32`: read under a lock it is refused, and read in `main` the program stops with the
/// error before `main` runs.
#[test]
fn a_constant_of_a_std_call_its_check_refuses_stays_module_state() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let wide = "function wide(): string {\n  return (12.5).toFixed(200);\n}\n\n";
    let wide_f32 = "function wide(): string {\n  return (0.5 as f32).toFixed(200);\n}\n\n";
    let shapes = [
        ("", "(12.5).toFixed(200)"),
        (wide, "wide()"),
        (wide_f32, "wide()"),
    ];
    for (function, init) in shapes {
        let locked = format!(
            "{function}{}",
            STD_UNDER_LOCK.replace("(12.5).toFixed(2)", init)
        );
        let plain = format!("{function}const bad = {init};\n\nfunction main() {{\n  console.log(\"start\");\n  console.log(bad);\n}}\n");
        for (out, hooks) in [
            ("off", Some("0")),
            ("filled", Some("fill")),
            ("linked", None),
        ] {
            let what = format!("{function}{init}, {out}");
            let o = build(dir, &locked, out, hooks);
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(!o.status.success(), "{what}: built");
            assert!(
                err.contains("may use module state: it uses `fixed`"),
                "{what}: {err}"
            );
            let o = build(dir, &plain, out, hooks);
            assert!(
                o.status.success(),
                "{what}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            let exe = dir.join(format!("{out}{}", std::env::consts::EXE_SUFFIX));
            let r = no_window::command(&exe).output().unwrap();
            let (stdout, stderr) = (
                String::from_utf8_lossy(&r.stdout),
                String::from_utf8_lossy(&r.stderr),
            );
            assert!(!r.status.success() && stdout.is_empty(), "{what}: {stdout}");
            assert!(stderr.contains("RangeError"), "{what}: {stderr}");
        }
    }
}
