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

/// A closure called by its constant's name, beside one of the same type that throws.
const BY_NAME: &str = r#"function twice(n: number): number {
  const by = (i: number): number => i * 2;
  return by(n) + by(1);
}
function far(n: number): number {
  const no = (i: number): number => {
    if (i > 900) throw new RangeError("far");
    return i;
  };
  return no(n);
}
function sum(n: number): number {
  try {
    return twice(n) + far(n);
  } catch {
    return -1;
  }
}
"#;

/// An edit of other code says nothing about what that closure throws: it moved in memory alone.
#[test]
fn an_edit_beside_a_closure_called_by_name_lowers_what_it_changed() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    let with = |size, code: &str| program(size, "a", code) + BY_NAME;
    let mark = dev.mark();
    save(&main, &with(1, "sum(size())"));
    dev.wait_stdout(mark, "a5")
        .unwrap_or_else(|e| panic!("{e}"));
    for i in 2..=4 {
        let mark = dev.mark();
        save(&main, &with(1, &format!("(sum(size()) * {i} + size())")));
        dev.wait_stdout(mark, &format!("a{}", 5 * i + 1))
            .unwrap_or_else(|e| panic!("{i}: {e}"));
        from_what_was_kept(&dev, mark);
    }
}

/// Closures of one type kept in a list, two that throw nothing about one that does.
const KEPT: &str = r#"function clicks(n: number): number {
  const text = "ab";
  const all: (() => number)[] = [
    () => { return n; },
    () => { if (n > 900) throw new RangeError("far"); return 1; },
    () => { return `${text}c`.length; },
  ];
  let sum = 0;
  for (const click of all) sum += click();
  return sum;
}
function clicked(n: number): number {
  try { return clicks(n); } catch { return -1; }
}
"#;

/// An edit of a closure's own code leaves what the closures of its type throw as it was: only what
/// it changed is lowered again.
#[test]
fn an_edit_in_a_closure_lowers_what_it_changed() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    let whole = program(1, "a", "(sum(size()) * 100 + clicked(size()))") + BY_NAME + KEPT;
    let mark = dev.mark();
    save(&main, &whole);
    dev.wait_stdout(mark, "a505")
        .unwrap_or_else(|e| panic!("{e}"));
    let edits = [
        // A text, a line, and in one called by its name.
        ("}c`", "}cde`", "a507"),
        (
            "{ return n; }",
            "{ let again = 1; again += 1; return n + again; }",
            "a507",
        ),
        (
            "=> i * 2;",
            "=> { let k = i; k += 1; return k * 2; };",
            "a905",
        ),
    ];
    for (from, to, shown) in edits {
        let edited = whole.replacen(from, to, 1);
        assert_ne!(edited, whole, "{from}");
        for (text, shown) in [(&edited, shown), (&whole, "a505")] {
            let mark = dev.mark();
            save(&main, text);
            dev.wait_stdout(mark, shown)
                .unwrap_or_else(|e| panic!("{from}: {e}"));
            from_what_was_kept(&dev, mark);
        }
    }
    // One more that throws, as one of its type does already.
    let more = "  let sum = 0;\n  all.push(() => { if (n > 800) throw new RangeError(\"on\"); return 2; });";
    let edited = whole.replacen("  let sum = 0;", more, 1);
    let mark = dev.mark();
    save(&main, &edited);
    dev.wait_stdout(mark, "a507")
        .unwrap_or_else(|e| panic!("one more: {e}"));
    // (It is lowered whole for what else is new; not for what may throw.)
    let said = dev.stderr_since(mark);
    let bad = said.iter().find(|l| l.contains("what can throw"));
    assert!(bad.is_none(), "{bad:?}");
}
