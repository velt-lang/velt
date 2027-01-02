//! Function values that a swap leaves with their old code (docs/internals/design/hot-reload.md, decision 6):
//! when none of them is left soon after, nothing more happens; while some are, the program restarts behind.

use super::*;

const SWAPPED: &str = "velt dev: hot-swapped";
const IN_USE: &str = "is still in use: the program restarts with the new version";
const RESTARTED: &str = "velt dev: restarted (";
const CHECKED: &str = "velt dev: the version handed over is checked";
const NONE_LEFT: &str = "velt dev: no function made before is in use any more: no restart";

/// How long old code may stay in these tests.
const SOON: (&str, &str) = ("VELT_DEV_OLD_CODE_MS", "200");

/// `make(n, m)` gives a function with `body`; `main` runs `each`, again and again, after `first`.
fn program(body: &str, first: &str, each: &str) -> String {
    format!(
        "import {{ existsSync }} from \"velt/fs\";\nfunction make(n: number, m: number): () => string {{\n  \
         return () => {body};\n}}\nasync function main() {{\n  let held = make(1, 2);\n{first}  while (true) \
         {{\n{each}    console.log(held());\n    await sleep(10);\n  }}\n}}\n"
    )
}

struct Case {
    // (Dropped first: Windows removes no directory that a program runs in.)
    dev: Dev,
    dir: TestDir,
}

impl Case {
    fn start(main: &str, env: &[(&str, &str)]) -> Case {
        let dir = TestDir::new();
        save(&dir.path().join("main.velt"), main);
        let env = [&[SOON], env].concat();
        let dev = Dev::start_with_env(dir.path(), &["-v"], &env);
        let case = Case { dir, dev };
        case.says(Mark::default(), "velt dev: started");
        case
    }

    fn save(&self, text: &str) -> Mark {
        let mark = self.dev.mark();
        save(&self.dir.path().join("main.velt"), text);
        mark
    }

    fn says(&self, mark: Mark, line: &str) {
        (self.dev.wait_stderr(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    }

    /// The program restarts with the version it is handed, and that is the one its sources give: known some
    /// seconds after.
    fn restarts_right(&self, mark: Mark) {
        self.says(mark, RESTARTED);
        self.says(mark, CHECKED);
        assert_eq!(self.said(mark, "a fault in velt"), 0);
    }

    fn prints(&self, mark: Mark, line: &str) {
        (self.dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    }

    fn said(&self, mark: Mark, line: &str) -> usize {
        let said = self.dev.stderr_since(mark);
        said.iter().filter(|l| l.contains(line)).count()
    }
}

/// One that is held for good keeps its old code, and the program restarts, with the version handed over or
/// one that is built.
#[test]
fn a_function_that_stays_restarts_the_program_behind() {
    // The save after comes when the version handed over is checked, or before.
    for (hands, waits) in [("on", true), ("on", false), ("off", false)] {
        let case = Case::start(&program("`one ${n}`", "", ""), &[("VELT_DEV_HANDS", hands)]);
        case.prints(Mark::default(), "one 1");
        let mark = case.save(&program("`two ${n} ${m}`", "", ""));
        case.says(mark, SWAPPED);
        case.says(mark, IN_USE);
        match waits {
            true => case.restarts_right(mark),
            false => case.says(mark, RESTARTED),
        }
        case.prints(mark, "two 1 2");
        assert_eq!(case.said(mark, IN_USE), 1, "{hands}");
        // The new program is the version saved last, and takes the next save.
        let mark = case.save(&program("`three ${n} ${m}`", "", ""));
        case.says(mark, SWAPPED);
        case.prints(mark, "three 1 2");
        assert_eq!(case.said(mark, RESTARTED), 0, "{hands}");
    }
}

/// One that is made again all the time is new at once: not a word.
#[test]
fn a_function_made_again_is_new_without_a_word() {
    let each = "    held = make(1, 2);\n";
    let case = Case::start(&program("`one ${n}`", "", each), &[]);
    case.prints(Mark::default(), "one 1");
    for text in ["`two ${n} ${m}`", "`three ${n}`", "\"four\" + m"] {
        let mark = case.save(&program(text, "", each));
        case.says(mark, SWAPPED);
        // (More prints than the time old code gets.)
        for _ in 0..40 {
            let line = case.dev.mark();
            let shown = text.replace("${n}", "1").replace("${m}", "2");
            let shown = shown.replace('`', "").replace("\"four\" + m", "four2");
            case.prints(line, &shown);
        }
        assert_eq!(
            case.said(mark, IN_USE) + case.said(mark, RESTARTED),
            0,
            "{text}"
        );
    }
}

/// The last old one ends while the restart is made ready: it is called off, and the program goes on.
#[test]
fn a_restart_is_called_off_when_the_last_one_ends() {
    let each = "    if (existsSync(\"go\")) held = make(1, 2);\n    calls += 1;\n    if (calls > 5) console.log(\"goes on\");\n";
    let first = "  let calls = 0;\n";
    // The process for the restart builds when `builds` is there, which it isn't from the first start on: the
    // restart is in the making until it is called off, however fast a build is.
    let gate = TestDir::new();
    let builds = gate.path().join("builds");
    save(&builds, "");
    let env = [
        ("VELT_DEV_HANDS", "off"),
        ("VELT_DEV_BUILD_AFTER", builds.to_str().unwrap()),
    ];
    let case = Case::start(&program("`one ${n}`", first, each), &env);
    case.prints(Mark::default(), "goes on");
    std::fs::remove_file(&builds).unwrap();
    let mark = case.save(&program("`two ${n} ${m}`", first, each));
    case.says(mark, IN_USE);
    save(&case.dir.path().join("go"), "");
    case.says(mark, NONE_LEFT);
    case.prints(mark, "two 1 2");
    let mark = case.save(&program("`three ${n} ${m}`", first, each));
    case.says(mark, SWAPPED);
    case.prints(mark, "three 1 2");
    assert_eq!(case.said(Mark::default(), RESTARTED), 0);
}

/// A save while the restart is made ready: the newest version is the one the program restarts into, for the
/// old functions of both versions.
#[test]
fn a_save_in_between_takes_the_place_of_the_restart() {
    let case = Case::start(&program("`one ${n}`", "", ""), &[("VELT_DEV_HANDS", "off")]);
    case.prints(Mark::default(), "one 1");
    let first = case.save(&program("`two ${n} ${m}`", "", ""));
    case.says(first, IN_USE);
    let mark = case.save(&program("`three ${m} ${n}`", "", ""));
    case.says(mark, SWAPPED);
    case.says(mark, RESTARTED);
    case.prints(mark, "three 2 1");
    assert_eq!(case.said(first, RESTARTED), 1);
    let lines = case.dev.stderr_since(first);
    assert!(!lines.iter().any(|l| l.contains("two 1 2")), "{lines:?}");
}

/// A function that captures nothing is not counted: once its old code is called, a while after the save, the
/// program restarts.
#[test]
fn a_function_without_captures_restarts_when_it_is_called() {
    let case = Case::start(&program("\"one\"", "", ""), &[]);
    case.prints(Mark::default(), "one");
    let mark = case.save(&program("`two ${n}`", "", ""));
    case.says(mark, SWAPPED);
    case.says(
        mark,
        "is gone, and its old code is still called: the program restarts",
    );
    case.says(mark, RESTARTED);
    case.prints(mark, "two 1");
    assert_eq!(case.said(mark, IN_USE), 0);
}

/// A program whose functions end in every way there is, each time around: all capture `plus`, and one more
/// variable where `more` says so.
fn all_ways(more: &str) -> String {
    let body = "
class Holder { constructor(public f: () => number) {} }
class Res { constructor(public n: number) {} [Symbol.dispose]() { ended += 1; } }
let ended = 0;
let lines = 0;
function twice(f: (n: number) => number): number { return f(1) + f(2); }
function failing(f: () => number): number { f(); throw new Error(\"no\"); }
async function later(f: () => number): Promise<number> { await sleep(1); return f(); }
async function round(plus: number, more: number): Promise<string> {
  const xs = [1, 2, 3];
  const lent = xs.map((x) => x + plus + MORE).length;
  const nested = xs.map((x) => xs.filter((y) => y > x + plus + MORE).length).length;
  const given = twice((n) => n + plus + MORE);
  const helper = (n: number) => n + plus + MORE;
  const called = helper(1) + helper(2);
  let count = 0;
  const cell = () => { count += plus + MORE; return count; };
  const again = () => { count += 1; return cell() + count; };
  const kept = new Holder(cell);
  const list = [again, cell, kept.f];
  const copies = list.slice(1).concat(list);
  let caught = 0;
  try { failing(() => plus + MORE); } catch (e) { caught = 1; }
  const res = new Res(1);
  const owner = () => res.n + plus + MORE;
  const waited = await later(() => owner() + plus + MORE);
  const running = async () => { await sleep(1); return plus + MORE; };
  const both = await Promise.all([running(), running()]);
  const task = spawn(async () => { const inner = () => plus + MORE; await sleep(1); return inner(); });
  const early = (() => { for (const x of xs) { if (xs.some((y) => y === x + plus + MORE)) return 1; } return 0; })();
  function* gen() { const g = () => plus + MORE; yield g(); yield g(); }
  let sum = 0;
  for (const v of gen()) { sum += v; if (sum > 0) break; }
  const made = await task;
  const shared = () => plus + MORE;
  const copied = spawn(async () => { await sleep(1); return shared(); });
  const here = shared() + (await copied);
  const stored: (() => number)[] = [];
  const keeps: ((f: () => number) => void)[] = [(f) => { stored.push(f); }];
  keeps[0](() => plus + MORE);
  const stays = stored[0]();
  const steps = async function* () { yield plus + MORE; await sleep(1); yield plus; };
  let stepped = 0;
  for await (const v of steps()) { stepped += v; }
  for await (const v of steps()) { stepped += v; if (v > 0) break; }
  const unstarted = gen();
  const refuses = async () => { await sleep(1); if (plus + MORE > 0) throw new Error(\"no\"); return 1; };
  try { await refuses(); } catch (e) { stepped += 1; }
  const first = await Promise.race([running(), (async () => { await sleep(2); return plus + MORE; })()]);
  const task2 = spawn(running());
  if (stepped < 0 || first < 0 || (await task2) < 0) console.log(unstarted);
  return `${lent} ${nested} ${given} ${called} ${copies.length} ${caught} ${waited} ${both.length} ${made} ${early} ${sum} ${here} ${stays}`;
}
// (Not awaited by its name: `main` would hold its state, and restart.)
const rounds = [round];
async function main() {
  while (true) {
    const shown = await rounds[0](1, 2);
    lines += 1;
    if (lines % 3 === 0) console.log(shown);
    await sleep(5);
  }
}
";
    body.replace("MORE", more)
}

/// However a function value ends (lent to a call that returns or throws, called where it is made, in a
/// cell, an array, an object, a promise, a task, a generator left early; copied for a task or by a callee
/// that keeps it), it is counted out: after the save
/// that changes what each captures none is left: nothing is said, or, where the machine is so busy that the
/// old code's time passes before the program's next rounds, that it is in use and then that none is.
#[test]
fn every_way_a_function_ends_is_counted() {
    let case = Case::start(&all_ways("0"), &[]);
    let one = "3 3 5 5 5 1 3 2 1 1 1 2 1";
    case.prints(Mark::default(), one);
    let two = "3 3 9 9 5 1 7 2 3 0 3 6 3";
    let mut from = Mark::default();
    for (more, shown) in [("more", two), ("0", one), ("more", two)] {
        let mark = case.save(&all_ways(more));
        case.says(mark, SWAPPED);
        // (More rounds than the time old code gets.)
        for _ in 0..25 {
            case.prints(case.dev.mark(), shown);
        }
        if case.said(mark, IN_USE) > 0 {
            case.says(mark, NONE_LEFT);
        }
        from = mark;
    }
    let said = case.dev.stderr_since(Mark::default());
    let (used, ended) = (
        case.said(Mark::default(), IN_USE),
        case.said(Mark::default(), NONE_LEFT),
    );
    assert_eq!((used, case.said(from, RESTARTED)), (ended, 0), "{said:?}");
}

/// One given away, which nobody asks about, is found by its count whoever holds it: a timer, a module's variable,
/// an object's field, a promise that waits. The save restarts the program behind.
#[test]
fn a_function_given_away_is_found_whoever_holds_it() {
    let source = |give: &str, body: &str| {
        format!(
            "class Win {{ beforeClose: (() => string) | null = null; }}\nconst win = new Win();\nconst registry: (() => string)[] = [];\nlet said = \"\";\nfunction setup(n: number, m: number): void \
             {{\n  const own = () => {{ said = {body}; return said; }};\n  {give}\n}}\nconst setups = [setup];\n\
             async function main() {{\n  setups[0](1, 2);\n  while (true) {{\n    console.log(\"runs \" + \
             said);\n    await sleep(10);\n  }}\n}}\n"
        )
    };
    for give in [
        "setInterval(() => { own(); }, 5);",
        "registry.push(own);",
        "win.beforeClose = own;",
        "sleep(1000000000).then(() => { own(); });",
    ] {
        let case = Case::start(&source(give, "`one ${n}`"), &[]);
        case.prints(Mark::default(), "runs ");
        let mark = case.save(&source(give, "`two ${n} ${m}`"));
        case.says(mark, SWAPPED);
        case.says(mark, IN_USE);
        case.restarts_right(mark);
        assert_eq!(case.said(mark, IN_USE), 1, "{give}");
    }
}

/// The body of an async or generator closure goes on after the value it was called by is gone: a loop without
/// end, a promise that comes after the save, a generator left in the middle or before it started.
#[test]
fn a_body_that_still_runs_is_old_code_in_use() {
    let source = |give: &str, now: &str| {
        format!(
            "const steps: Iterator<string>[] = [];\nconst later: AsyncGenerator<string>[] = [];\nfunction \
             setup(n: number, m: number): void {{\n  {}\n}}\nconst setups = [setup];\nasync function main() \
             {{\n  setups[0](1, 2);\n  while (true) {{\n    console.log(\"runs\");\n    await sleep(10);\n  \
             }}\n}}\n",
            give.replace("NOW", now)
        )
    };
    for give in [
        "const f = async () => { while (true) { console.log(NOW); await sleep(20); } }; spawn(f());",
        "spawn(async () => { while (true) { console.log(NOW); await sleep(20); } });",
        "const f = async () => { await sleep(1000000000); console.log(NOW); }; f().then(() => {});",
        "const f = function* () { yield NOW; yield NOW; }; const g = f(); g.next(); steps.push(g);",
        "const f = function* () { yield NOW; }; steps.push(f());",
        "const f = async function* () { yield NOW; }; later.push(f());",
    ] {
        let case = Case::start(&source(give, "`one ${n}`"), &[]);
        case.prints(Mark::default(), "runs");
        let mark = case.save(&source(give, "`two ${n} ${m}`"));
        case.says(mark, SWAPPED);
        case.says(mark, IN_USE);
        case.restarts_right(mark);
        assert_eq!(case.said(mark, IN_USE), 1, "{give}");
    }
}

/// The only closure of a function is taken out and put back, twice, with a value of the first version kept and
/// without: each time it is another one, and the kept one goes on as it is.
#[test]
fn a_function_taken_out_and_put_back_is_another_one() {
    let source = |made: &str, keep: bool| {
        format!(
            "const kept: (() => string)[] = [];\nfunction plain(): string {{ return \"plain\"; }}\nfunction \
             make(n: number): () => string {{ {made} }}\nconst makes = [make];\nconst plains = [plain];\nasync function main() {{\n  \
             while (true) {{\n    const f = plains[0]() === \"\" ? plains[0] : makes[0](1);\n    if ({keep} && kept.length === 0) kept.push(f);\n    \
             console.log(f() + \" kept \" + (kept.length > 0 ? kept[0]() : \"none\"));\n    await sleep(10);\n  \
             }}\n}}\n"
        )
    };
    let long = ("VELT_DEV_OLD_CODE_MS", "600000");
    for (keep, kept) in [(true, "in 1"), (false, "none")] {
        let (inside, out) = (
            source("return () => `in ${n}`;", keep),
            source("return plain;", keep),
        );
        let case = Case::start(&inside, &[long]);
        case.prints(Mark::default(), &format!("in 1 kept {kept}"));
        for _ in 0..2 {
            for (text, says) in [(&out, "plain"), (&inside, "in 1")] {
                let mark = case.save(text);
                case.says(mark, SWAPPED);
                case.prints(mark, &format!("{says} kept {kept}"));
            }
        }
        let said = case.dev.stderr_since(Mark::default());
        let other = |l: &&String| l.contains("restarted") || l.contains("error");
        assert_eq!(said.iter().find(other), None, "{said:?}");
    }
}
