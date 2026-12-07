//! Prelude modules loaded on use (#2248, std/prelude/on_use.velt): a program loads one only once
//! code it loads names what the module adds, in code (not in a comment or a string's text), and a
//! check that finds errors while one is not loaded is checked again with the whole prelude, so
//! what it reports is what it reports with every one of them loaded. std up front
//! (`VELT_EAGER_STD=1`) loads them on use still.
//! `VELT_DEBUG_ON_USE=1` says on stderr which modules loaded and why, and when a check is done
//! again.

use std::path::Path;

mod no_window;
mod test_dir;

/// `velt check` of `src` with `VELT_DEBUG_ON_USE=1` and the environment `env`: (stdout and
/// stderr's lines without the debug notes, the debug notes).
fn check(dir: &Path, name: &str, src: &str, env: &[(&str, &str)]) -> (String, Vec<String>) {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(&file)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_DEBUG_ON_USE", "1")
        .env_remove("VELT_EAGER_STD")
        .envs(env.iter().copied())
        .current_dir(dir)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let (notes, rest): (Vec<&str>, Vec<&str>) = text
        .lines()
        .partition(|l| l.starts_with("velt debug-on-use: "));
    let notes = notes
        .iter()
        .map(|l| l["velt debug-on-use: ".len()..].to_string())
        .collect();
    (rest.join("\n"), notes)
}

/// Whether `notes` say on-use module `module` (`timers`) was loaded.
fn loaded(notes: &[String], module: &str) -> bool {
    let prefix = format!("loaded std/prelude/{module}: ");
    notes.iter().any(|n| n.starts_with(&prefix))
}

/// A program that names a timer loads `timers`, one that doesn't (or names one only in a comment
/// or a string) does not; the weak classes load each for its own name.
#[test]
fn a_module_loads_when_code_names_what_it_adds() {
    let dir = test_dir::TestDir::new();
    let (out, notes) = check(
        dir.path(),
        "plain",
        "// setTimeout and WeakMap, in a comment\nfunction main() {\n  console.log(\"setTimeout WeakRef\");\n}\n",
        &[],
    );
    assert_eq!(out, "", "{notes:?}");
    for m in ["timers", "weak", "weak_ref", "weak_set", "rw_lock"] {
        assert!(!loaded(&notes, m), "{m}: {notes:?}");
    }
    let (out, notes) = check(
        dir.path(),
        "timer",
        "function main() {\n  const t = setTimeout(() => {}, 1);\n  clearTimeout(t);\n  const w = new WeakSet<object>();\n  console.log(w.has({}));\n}\n",
        &[],
    );
    assert_eq!(out, "", "{notes:?}");
    assert!(
        notes
            .iter()
            .any(|n| n == "loaded std/prelude/timers: `setTimeout` in main"),
        "{notes:?}"
    );
    assert!(loaded(&notes, "weak_set"), "{notes:?}");
    assert!(
        !loaded(&notes, "weak") && !loaded(&notes, "weak_ref"),
        "{notes:?}"
    );
}

/// Code naming every on-use module of std/prelude/on_use.velt (`bits` and `int_arith_wide` load
/// for std's own code), after the program.
const NAMES_ALL: &str = "function names(_a: WeakMap<object, i64>, _b: WeakRef<object>, _c: WeakSet<object>, _d: RwLock<i64>, _e: Timer) {}\n";

/// A check with errors while an on-use module was not loaded is done again with the whole
/// prelude, and reports what a check of a program that names every on-use module reports.
#[test]
fn a_check_with_errors_is_done_again_with_the_whole_prelude() {
    let dir = test_dir::TestDir::new();
    let src = "function main() {\n  const x: i64 = \"a\";\n  console.log(x.nope());\n}\n";
    let (lazy, notes) = check(dir.path(), "err", src, &[]);
    assert!(
        notes
            .iter()
            .any(|n| n == "checked again with the whole prelude"),
        "{notes:?}"
    );
    assert!(lazy.contains("error: mismatched types"), "{lazy}");
    // The same program naming every on-use module after its errors: all loaded by the scan.
    let all = format!("{src}{NAMES_ALL}");
    let (whole, notes) = check(dir.path(), "err", &all, &[]);
    assert!(
        !notes.iter().any(|n| n.starts_with("checked again")),
        "{notes:?}"
    );
    assert_eq!(lazy, whole);
    // std up front loads them on use still, and is done again the same way.
    let (eager, notes) = check(dir.path(), "err", src, &[("VELT_EAGER_STD", "1")]);
    assert!(
        notes.iter().any(|n| n.starts_with("checked again")),
        "{notes:?}"
    );
    assert_eq!(lazy, eager);
    // Without errors, once.
    let (out, notes) = check(
        dir.path(),
        "ok",
        "function main() {\n  console.log(1);\n}\n",
        &[],
    );
    assert_eq!(out, "");
    assert!(
        !notes.iter().any(|n| n.starts_with("checked again")),
        "{notes:?}"
    );
}
