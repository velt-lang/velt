//! Saves that come before the one before them is answered (`swap::settled`, `swap::ahead`): the
//! last one is what runs, and none makes the next begin from nothing.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use std::path::Path;
use std::time::Duration;

use reload_support::{Dev, Mark};
use test_dir::TestDir;

/// A program that prints `shown` whenever it is another.
fn program(size: usize, label: &str, code: &str) -> String {
    format!(
        "function size(): number {{ return {size}; }}\n\
         function label(): string {{ return \"{label}\"; }}\n\
         function shown(): string {{ return label() + {code}; }}\n\
         async function main() {{\n  let last = \"\";\n  while (true) {{\n    \
         const now = shown();\n    if (now !== last) console.log(now);\n    last = now;\n    \
         await sleep(1);\n  }}\n}}\n"
    )
}

/// Writes `path` as an editor does: beside it, then renamed into place.
fn save(path: &Path, text: &str) {
    let beside = path.with_extension("tmp");
    std::fs::write(&beside, text).unwrap();
    std::fs::rename(&beside, path).unwrap();
}

fn started(dir: &TestDir) -> Dev {
    save(&dir.path().join("main.velt"), &program(1, "a", "size()"));
    let env = [
        ("VELT_DEV_VERIFY", "1"),
        ("VELT_DEV_WARM", "1"),
        // Std's prebuilt hook library is linked beside the program, and the first save after it is
        // there is built cold to take it (veltc `prebuilt_jit.rs`): none, or that may be any of the
        // saves counted here.
        ("VELT_PREBUILT_HOOKS", "0"),
    ];
    let dev = Dev::start_with_env(dir.path(), &["-v"], &env);
    dev.wait_stdout(Mark::default(), "a1")
        .unwrap_or_else(|e| panic!("{e}"));
    dev
}

/// No save after `mark` was lowered whole, built cold, or unlike the cold build.
fn from_what_was_kept(dev: &Dev, mark: Mark) {
    let said = dev.stderr_since(mark);
    let whole = ["lowered all ", "the cold front end", "is not the cold one"];
    let bad = said.iter().find(|l| whole.iter().any(|w| l.contains(w)));
    assert!(bad.is_none(), "{bad:?}:\n{}", dev.transcript());
}

/// Two saves of another value, near each other: the second is an edit of literals alone still.
#[test]
fn two_saves_near_each_other_both_change_literals_alone() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    let mut size = 1;
    for apart in [30, 60, 95, 200] {
        let mark = dev.mark();
        save(&main, &program(size + 1, "a", "size()"));
        // timing: how far apart the saves are is what is tested; any distance must pass.
        std::thread::sleep(Duration::from_millis(apart));
        save(&main, &program(size + 2, "a", "size()"));
        size += 2;
        dev.wait_stdout(mark, &format!("a{size}"))
            .unwrap_or_else(|e| panic!("{apart} ms apart: {e}"));
        from_what_was_kept(&dev, mark);
    }
}

/// New code and another value, near each other: both run in the end.
#[test]
fn new_code_overtaken_by_another_value_keeps_both() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    for (i, apart) in [30, 60, 95, 200].into_iter().enumerate() {
        let mark = dev.mark();
        let code = format!("(size() * {} + {i})", i + 2);
        save(&main, &program(i + 5, "b", &code));
        // timing: see above.
        std::thread::sleep(Duration::from_millis(apart));
        save(&main, &program(i + 6, "c", &code));
        let last = format!("c{}", (i + 6) * (i + 2) + i);
        dev.wait_stdout(mark, &last)
            .unwrap_or_else(|e| panic!("{apart} ms apart: {e}"));
        from_what_was_kept(&dev, mark);
    }
}

/// A value that is dragged, a save every 50 ms: it is seen on its way, and the last one stays.
#[test]
fn a_row_of_saves_is_seen_on_its_way() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    let mark = dev.mark();
    for size in 101..=150 {
        save(&main, &program(size, "a", "size()"));
        // timing: see above.
        std::thread::sleep(Duration::from_millis(50));
    }
    dev.wait_stdout(mark, "a150")
        .unwrap_or_else(|e| panic!("{e}"));
    from_what_was_kept(&dev, mark);
    let said = dev.stderr_since(mark);
    let again = said.iter().any(|l| l.contains("meanwhile: again"));
    assert!(!again, "a value waited for the next:\n{}", dev.transcript());
}
