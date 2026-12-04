//! `console.log`'s line breaking as a prebuilt hook module (std/lang/hooks/inspect_layout_text.velt):
//! a custom inspect's text is one piece of the value laid out, which the program reports to the
//! module (`inspectAtom`, with `inspectAtomsSave` / `inspectAtomsRestore` around each custom
//! inspect). Those hooks are fallback hooks, lowered only where sema checked them: where the build
//! cache holds the module's object, the program calls them in the object, as it calls the layout,
//! and prints what it prints with the module compiled in.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod runtime_support;
mod test_dir;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `velt run -v a.velt` in `dir` with the repository's std and the build cache `dir/cache`;
/// `env` adds variables.
fn run(dir: &Path, env: &[(&str, &str)]) -> Output {
    runtime_support::build_native_runtime(&repo());
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "-v", "a.velt"])
        .current_dir(dir)
        .env("VELT_STD", repo().join("std"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        // A build the stamp finds up to date checks nothing: every build here compiles.
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS")
        .env_remove("VELT_RT_LINK");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    out
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

/// What the std cache's stats say of the layout's module.
fn found(o: &Output) -> &'static str {
    let err = text(&o.stderr);
    if err.contains("lang/hooks/inspect_layout_text: object found") {
        "object"
    } else if err.contains("lang/hooks/inspect_layout_text: no object") {
        "module"
    } else {
        panic!("no stats of the layout's module in\n{err}")
    }
}

/// Custom inspects' text in values broken across lines, one of them printing values of its own
/// while the outer value is printed (a golden, with Node's output): the same output with the
/// layout's module compiled in, when filling its object, and with the object linked.
#[test]
fn custom_inspect_text_is_one_piece_with_the_layout_s_object() {
    let golden = repo().join("tests/golden/std/inspect_layout_custom_nested");
    let src = std::fs::read_to_string(golden.with_extension("velt")).unwrap();
    let want = std::fs::read_to_string(golden.with_extension("out")).unwrap();
    let want = want.replace("\r\n", "\n");
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), src).unwrap();
    let off = run(dir, &[("VELT_PREBUILT_HOOKS", "0")]);
    assert_eq!(text(&off.stdout), want);
    let filled = run(dir, &[("VELT_PREBUILT_HOOKS", "fill")]);
    assert_eq!(
        (found(&filled), text(&filled.stdout).as_str()),
        ("module", want.as_str())
    );
    let served = run(dir, &[]);
    assert_eq!(
        (found(&served), text(&served.stdout).as_str()),
        ("object", want.as_str())
    );
}
