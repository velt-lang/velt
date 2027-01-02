//! A fault in std's own code says ` at std` in a release program on WebAssembly (`LowerOptions::
//! std_places_short`), and where in every other build; one in the program's own code says where in all.

use std::path::Path;

mod no_window;
mod test_dir;

/// The program: a check of its own, and std code with checks (`Map`, the text of a number).
const MAIN: &str = "function pick(xs: number[], i: number): number { return xs[i as usize]; }\n\
    const m = new Map<string, number>([[\"a\", 1.5], [\"b\", 2]]);\n\
    console.log([...m.values()].map((v) => pick([v, v + 1], m.size - 1)), 7 as i32 / (m.size as i32));\n";

fn vir(dir: &Path, args: &[&str]) -> String {
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .args(args)
        .current_dir(dir)
        .env("VELT_PREBUILT_HOOKS", "0")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn only_a_release_build_for_webassembly_leaves_them_out() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), MAIN).unwrap();
    const WASM: &str = "--target=wasm32-unknown-unknown";
    for (args, short) in [
        (&["--release", WASM][..], true),
        (&["--release", "-g", WASM], false),
        (&[WASM], false),
        (&["--release"], false),
    ] {
        let vir = vir(dir.path(), args);
        // (One instance of a function of std for all its callers in std.)
        assert_eq!(vir.contains(" at std/"), !short, "{args:?}");
        assert_eq!(vir.contains(" at std\""), short, "{args:?}");
        assert!(
            vir.contains(" at main.velt:1:"),
            "{args:?}: the program's own"
        );
    }
}
