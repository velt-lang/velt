//! A module-level value that a save adds and whose initializer throws when the running program first makes it
//! (docs/internals/design/hot-reload.md, decision 2): no code may read it, so the program restarts.

use super::*;

const SWAPPED: &str = "velt dev: hot-swapped";
const THREW: &str = "`pair` threw when it was made for the first time";

/// `main` prints `n` and what `shown` gives, again and again; `more` is at the module's level.
fn program(more: &str, shown: &str) -> String {
    format!(
        "let n = 0;\n{more}\nfunction made(v: number, most: number): number[] {{\n  if (v > most) throw new \
         Error(`${{v}} is too much`);\n  return [v, v];\n}}\n\nfunction line(): string {{\n  n += 1;\n  return \
         {shown};\n}}\n\nasync function main() {{\n  console.log(`${{made(1, 2)}}`);\n  while (true) {{\n    \
         console.log(line());\n    await sleep(10);\n  }}\n}}\n"
    )
}

fn start() -> (Dev, TestDir) {
    let dir = TestDir::new();
    save(&dir.path().join("main.velt"), &program("", "`n=${n}`"));
    let dev = Dev::start(dir.path(), &["-v"]);
    dev.wait_stdout(Mark::default(), "n=20").unwrap();
    (dev, dir)
}

fn edit((dev, dir): &(Dev, TestDir), text: &str) -> Mark {
    let mark = dev.mark();
    save(&dir.path().join("main.velt"), text);
    mark
}

/// It throws for what the running program has in `n`, and not in one that starts.
#[test]
fn one_that_throws_restarts_the_program() {
    let case = start();
    let mark = edit(
        &case,
        &program("const pair = made(n, 5);", "`n=${n} ${pair}`"),
    );
    let dev = &case.0;
    dev.wait_stderr(mark, SWAPPED).unwrap();
    dev.wait_stderr(mark, "is too much").unwrap();
    dev.wait_stderr(mark, &format!("velt dev: restarted ({THREW})"))
        .unwrap();
    dev.wait_stdout(mark, "n=1 0,0").unwrap();
}

/// One that throws in every program is taken back by the next save, which finds no program that goes on.
#[test]
fn the_save_that_mends_it_starts_the_program_again() {
    let case = start();
    let bad = program("const pair = made(9, 5);", "`n=${n} ${pair}`");
    let mark = edit(&case, &bad);
    case.0.wait_stderr(mark, "9 is too much").unwrap();
    let mark = edit(&case, &bad.replace("made(9", "made(4"));
    case.0.wait_stdout(mark, "n=1 4,4").unwrap();
}
