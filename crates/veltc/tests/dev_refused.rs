//! `velt dev` after a save that only a restart takes in, and whose new host fails to build: the old
//! program goes on, and each later save is compared with that program, not with the version that never
//! ran.

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};
use test_dir::TestDir;

/// Its functions are held by a timer and by an array. Nothing calls `fails`, as
/// no library has the C function it calls: a host whose program does doesn't build.
const PROGRAM: &str = "declare c(\"c\") function nope(): i32;
function fails(): string {
  // SAFETY: there is none.
  const n = unsafe { nope() };
  return `${n}`;
}
let n = 0;
function word(): string { return \"one\"; }
function other(): string { return \"red\"; }
function made(): (() => string)[] {
  return [
    () => `a ${other()}`,
    () => `b ${word()} ${n}`,
  ];
}
const held = made();
setInterval(() => { n += 1; console.log(held.map((f) => f()).join(\" \")); }, 10);
";

const MANIFEST: &str = "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"app\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } },
};
";

/// `text` with `word` calling [`PROGRAM`]'s `fails`: an edit of a body alone.
fn fails(text: &str) -> String {
    text.replace("return \"one\";", "return fails();")
}

struct Session {
    /// Before its directory: fields are dropped in this order, and Windows removes none that a program
    /// runs in.
    dev: Dev,
    dir: TestDir,
}

impl Session {
    fn start() -> Session {
        let dir = TestDir::new();
        std::fs::write(dir.path().join("package.velt"), MANIFEST).unwrap();
        std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
        let dev = Dev::start(dir.path(), &[]);
        let session = Session { dev, dir };
        session.count(Mark::default(), "a red b one");
        session
    }

    /// Saves `text`; what `velt dev` then says, one of the lines a save ends with.
    fn save(&self, text: &str) -> (Mark, String) {
        let mark = self.dev.mark();
        std::fs::write(self.dir.path().join("main.velt"), text).unwrap();
        let ends = [
            "velt dev: hot-swapped",
            "velt dev: restarted",
            "velt dev: build failed",
        ];
        let said = self.dev.wait_stderr_any(mark, &ends);
        said.unwrap_or_else(|e| panic!("{e}"));
        let lines = self.dev.stderr_since(mark);
        let end = lines
            .into_iter()
            .find(|l| ends.iter().any(|e| l.starts_with(e)));
        (mark, end.unwrap())
    }

    /// The number the program prints after `text`, once it does.
    fn count(&self, mark: Mark, text: &str) -> u32 {
        let line = self
            .dev
            .stdout_line(mark, text)
            .unwrap_or_else(|e| panic!("{e}"));
        line.rsplit(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    fn refused(&self, text: &str) {
        let (_, said) = self.save(text);
        assert!(
            said.contains("the previous version keeps running"),
            "{said}"
        );
    }

    /// Saves `text`, which the program takes in: it goes on counting, and prints `shows`.
    fn swapped(&self, text: &str, functions: usize, shows: &str) {
        let before = self.count(Mark::default(), " b ");
        let (mark, said) = self.save(text);
        assert!(
            said.starts_with(&format!("velt dev: hot-swapped {functions} function")),
            "{said}"
        );
        assert!(self.count(mark, shows) > before, "{shows}");
    }
}

#[test]
fn a_save_after_a_refused_one_is_compared_with_what_runs() {
    let s = Session::start();
    let text_state = |t: &str| {
        t.replace("let n = 0", "let n = \"0\"")
            .replace("n += 1", "n += \"1\"")
    };
    // Two in a row, the second with another body edited.
    s.refused(&fails(&text_state(PROGRAM)));
    s.refused(&fails(&text_state(&PROGRAM.replace("red", "blue"))));
    // Taken back: the text is that of the program that runs.
    s.swapped(PROGRAM, 0, "a red b one");
    s.refused(&fails(&text_state(PROGRAM)));
    s.swapped(&PROGRAM.replace("one", "two"), 1, "a red b two");
    // Only the body is mended: the rest of the refused save is not in the program either.
    s.refused(&fails(&text_state(PROGRAM)));
    let (_, said) = s.save(&text_state(&PROGRAM.replace("one", "three")));
    let restarted = "velt dev: restarted (the type of a module state slot changed)";
    assert!(said.starts_with(restarted), "{said}");
}

#[test]
fn a_save_after_one_that_could_not_be_compiled() {
    let s = Session::start();
    let blue = PROGRAM.replace("red", "blue");
    s.refused(&fails(&blue));
    s.swapped(&blue, 1, "a blue b one");
    s.refused(&fails(PROGRAM));
    s.swapped(&PROGRAM.replace("one", "two"), 2, "a red b two");
}

#[test]
fn a_closure_that_a_refused_save_took_out_is_put_back() {
    let s = Session::start();
    let without = PROGRAM.replace("    () => `a ${other()}`,\n", "");
    s.refused(&fails(&without));
    s.swapped(PROGRAM, 0, "a red b one");
    s.refused(&fails(&without));
    s.swapped(&PROGRAM.replace("red", "blue"), 1, "a blue b one");
}
