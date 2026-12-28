//! `velt dev` says a mistake in a saved body from the check of the running version's facts, and checks
//! the whole program behind it: which says nothing twice, and which a newer save ends.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};
use test_dir::TestDir;

const SAID: &str = "velt dev: the previous version keeps running; checking the whole program";

/// A program with `more` functions besides the one that is edited, so that a whole check takes a while.
fn program(word: &str, more: usize) -> String {
    let mut text = String::from(
        "async function main() { console.log(word()); while (true) { await sleep(20); show(); } }
let last = \"\";
function show() { const w = word(); if (w !== last) { last = w; console.log(w); } }
",
    );
    for i in 0..more {
        text += &format!(
            "class C{i} {{ n: number = {i}; add(k: number): number {{ this.n += k; return this.n; }} }}\nexport function f{i}(xs: number[]): number {{ const c = new C{i}(); return xs.map((x) => c.add(x)).length; }}\n"
        );
    }
    text += &format!("function word(): string {{ return {word}; }}\n");
    text
}

struct Case {
    dir: TestDir,
    dev: Dev,
}

impl Case {
    fn start(more: usize) -> Case {
        let dir = TestDir::new();
        std::fs::write(dir.path().join("main.velt"), program("\"one\"", more)).expect("written");
        let dev = Dev::start(dir.path(), &[]);
        let case = Case { dir, dev };
        case.wait(Mark::default(), "velt dev: started");
        case
    }

    fn save(&self, word: &str, more: usize) -> Mark {
        let mark = self.dev.mark();
        // (An editor's way: whole or not at all.)
        let new = self.dir.path().join("main.tmp");
        std::fs::write(&new, program(word, more)).expect("written");
        std::fs::rename(new, self.dir.path().join("main.velt")).expect("renamed");
        mark
    }

    fn wait(&self, mark: Mark, line: &str) {
        self.dev
            .wait_stderr(mark, line)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn count(&self, mark: Mark, what: &str) -> usize {
        let lines = self.dev.stderr_since(mark);
        lines.iter().filter(|l| l.contains(what)).count()
    }
}

#[test]
fn a_mistake_is_said_once_and_the_program_goes_on() {
    let case = Case::start(0);
    for (word, message) in [
        ("missing", "missing"),
        ("5", "mismatched types"),
        ("\"a\".lenght", "lenght"),
    ] {
        let mark = case.save(word, 0);
        case.wait(mark, SAID);
        assert_eq!(case.count(mark, "error"), 1, "before the whole check");
        case.wait(
            mark,
            "velt dev: build failed (the previous version keeps running)",
        );
        let lines = case.dev.stderr_since(mark);
        let errors: Vec<_> = lines.iter().filter(|l| l.contains("error")).collect();
        assert!(
            matches!(errors[..], [e] if e.contains(message)),
            "{lines:?}"
        );
        assert_eq!(case.count(mark, "so far"), 0, "{lines:?}");
    }
    let mark = case.save("\"two\"", 0);
    case.wait(mark, "velt dev: hot-swapped 1 function");
    case.dev
        .wait_stdout(mark, "two")
        .unwrap_or_else(|e| panic!("{e}"));
}

/// The save that mends a mistake doesn't wait for the whole check of the mistaken one.
#[test]
fn the_save_that_mends_it_ends_the_whole_check() {
    const MORE: usize = 600;
    let case = Case::start(MORE);
    let first = case.save("missing", MORE);
    case.wait(first, SAID);
    // Another mistake, then none.
    let mark = case.save("another", MORE);
    case.wait(mark, SAID);
    let mark = case.save("\"two\"", MORE);
    case.wait(mark, "velt dev: hot-swapped 1 function");
    let lines = case.dev.stderr_since(first);
    assert_eq!(case.count(first, "build failed"), 0, "{lines:?}");
    assert_eq!(case.count(first, "error"), 2, "{lines:?}");
    case.dev
        .wait_stdout(mark, "two")
        .unwrap_or_else(|e| panic!("{e}"));
}
