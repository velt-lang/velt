//! Module constants that prebuilt hooks initialize (velt_common `std_hooks/prebuilt.rs`) are the
//! same whether the build links the hooks' objects or compiles their modules (velt_sema
//! `body/pure_hooks.rs`).

use std::path::Path;
use std::process::Output;

mod no_window;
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
