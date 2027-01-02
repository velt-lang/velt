//! Functions that a save takes out and that values of the running program may still call
//! (docs/internals/design/hot-reload.md, decision 6): the program goes on, and restarts where one is called.

use super::*;

const SWAPPED: &str = "velt dev: hot-swapped";
const RESTARTED: &str = "velt dev: restarted";
const CALLED: &str =
    "a function in `setup` (main.velt) is gone, and its old code is still called: the program restarts";

/// `setup` runs once, sets a timer of its own and does `first`; `line` gives `shown`, again and again.
fn program(first: &str, shown: &str) -> String {
    format!(
        "let ticks = 0;\nlet timers = 0;\nlet at = 0;\nconst kept: (() => string)[] = [];\nfunction keep(f: () => string): void {{\n  \
         kept.push(f);\n}}\nfunction setup(): void {{\n  setTimeout(() => {{ timers += 1; }}, 1);\n  {first}\n}}\nfunction line(): string {{\n  \
         {shown}\n}}\nasync function main() {{\n  setup();\n  while (true) {{\n    \
         console.log(line());\n    at += 1;\n    console.log(`at ${{at}}`);\n    await sleep(10);\n  }}\n}}\n"
    )
}

const CALLS: &str = "return `${kept.map((f) => f()).join()}.`;";
const COUNTS: &str = "return `${kept.length} ${ticks > 0}.`;";

fn start(text: &str) -> (Dev, TestDir) {
    let dir = TestDir::new();
    save(&dir.path().join("main.velt"), text);
    let dev = Dev::start(dir.path(), &["-v"]);
    dev.wait_stdout(Mark::default(), "at 20").unwrap();
    (dev, dir)
}

fn edit((dev, dir): &(Dev, TestDir), text: &str) -> Mark {
    let mark = dev.mark();
    save(&dir.path().join("main.velt"), text);
    mark
}

fn times(dev: &Dev, mark: Mark, line: &str) -> usize {
    let said = dev.stderr_since(mark);
    said.iter().filter(|l| l.contains(line)).count()
}

/// Two that go at once, each called on every line: said once, and one restart.
#[test]
fn ones_that_are_still_called_restart_the_program_once() {
    let both = "keep(() => \"one\");\n  keep(() => \"two\");";
    let case = start(&program(both, CALLS));
    let mark = edit(&case, &program("", CALLS));
    let dev = &case.0;
    dev.wait_stderr(mark, SWAPPED).unwrap();
    // The old ones run on meanwhile.
    dev.wait_stdout(mark, "one,two.").unwrap();
    dev.wait_stderr(mark, CALLED).unwrap();
    dev.wait_stderr(mark, RESTARTED).unwrap();
    // Well after the second a second restart would take.
    dev.wait_stdout(dev.mark(), "at 300").unwrap();
    dev.wait_stdout(dev.mark(), ".").unwrap();
    assert_eq!(times(dev, mark, CALLED), 1);
    assert_eq!(times(dev, mark, RESTARTED), 1);
}

/// One that is held and not called, and one that is called for the last time as the page is drawn again.
#[test]
fn one_that_is_called_no_more_is_no_reason() {
    for after in [
        COUNTS,
        "const t = kept.map((f) => f()).join(); kept.length = 0; return `${t}.`;",
    ] {
        let case = start(&program("keep(() => \"one\");", CALLS));
        let mark = edit(&case, &program("", after));
        let dev = &case.0;
        dev.wait_stderr(mark, SWAPPED).unwrap();
        // Well after the second the program has for it.
        dev.wait_stdout(mark, "at 400").unwrap();
        assert_eq!(times(dev, mark, "is still called"), 0);
        assert_eq!(times(dev, mark, RESTARTED), 0);
    }
}

/// One in a list and one that a timer has, called long after the save: nothing is said before, and then the program
/// restarts, with its state made anew.
#[test]
fn one_that_is_called_much_later_restarts_the_program_then() {
    let late =
        "const t = at > 250 && kept.length > 0 ? kept[0]() : \"none\"; return `${t} ${ticks}.`;";
    let timer = "return `none ${ticks}.`;";
    for (first, shown) in [
        ("keep(() => \"one\"); ticks += 1;", late),
        (
            "setTimeout(() => { ticks += 10; }, 3000); ticks += 1;",
            timer,
        ),
    ] {
        let case = start(&program(first, shown));
        let mark = edit(&case, &program("", shown));
        let dev = &case.0;
        dev.wait_stderr(mark, SWAPPED).unwrap();
        dev.wait_stdout(mark, "none 1.").unwrap();
        dev.wait_stderr(mark, RESTARTED).unwrap();
        let said = dev.stderr_since(mark);
        let note = said
            .iter()
            .filter(|l| l.contains(CALLED))
            .collect::<Vec<_>>();
        assert!(
            note.len() == 1 && note[0].ends_with("its state starts over"),
            "{said:?}"
        );
        // (`setup` has no handler to give any more, and counts nothing.)
        dev.wait_stdout(dev.mark(), "none 0.").unwrap();
        dev.wait_stdout(dev.mark(), "at 300").unwrap();
        assert_eq!(times(dev, mark, RESTARTED), 1);
    }
}

/// One whose code runs at the save and goes on without a call: in an `await`, and in a loop.
#[test]
fn one_that_may_run_on_by_itself_restarts_the_program_at_once() {
    for first in [
        "const go = async () => { while (true) { ticks += 1; await sleep(5); } };\n  void go();",
        "keep(() => { let t = \"\"; for (const f of [() => \"a\", () => \"b\"]) t += f(); return t; });",
    ] {
        let case = start(&program(first, COUNTS));
        let mark = edit(&case, &program("", COUNTS));
        let dev = &case.0;
        dev.wait_stderr(mark, RESTARTED).unwrap();
        dev.wait_stdout(mark, "0 false.").unwrap();
        assert_eq!(times(dev, mark, SWAPPED), 0);
    }
}
