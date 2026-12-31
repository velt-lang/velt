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
    dev.wait_outcome(mark);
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
    dev.wait_outcome(mark);
    let said = dev.stderr_since(mark);
    let bad = said.iter().find(|l| l.contains("what can throw"));
    assert!(bad.is_none(), "{bad:?}");
}

/// Functions kept in constants of a module, one of each kind that throws nothing beside one that does.
const LIB: &str = r#"export const by = (i: number): number => i * 2;
export const far = (i: number): number => { if (i > 900) throw new RangeError("far"); return i; };
export const steps = function* (n: number): Generator<number> { yield n; };
export const wild = function* (n: number): Generator<number> { if (n > 900) throw new RangeError("wild"); yield n; };
export const late = async (n: number): Promise<number> => n;
export const lost = async (n: number): Promise<number> => { if (n > 900) throw new RangeError("lost"); return n; };
"#;

/// Uses each of [`LIB`]'s in a `try`, and prints what they give whenever it is another.
const USES: &str = r#"import { by, far, late, lost, steps, wild } from "./lib";
function called(n: number): number { try { return by(n); } catch { return -1; } }
function mapped(n: number): number { try { return [n].map(by)[0]!; } catch { return -1; } }
function stepped(n: number): number {
  try { let s = 0; for (const x of steps(n)) s += x; return s; } catch { return -1; }
}
async function awaited(n: number): Promise<number> { try { return await late(n); } catch { return -1; } }
async function main() {
  const f = [far][0]!, g = [wild][0]!, h = [lost][0]!;
  try { f(1); for (const x of g(1)) f(x); await h(1); } catch {}
  let last = "";
  while (true) {
    const now = `${called(2)} ${mapped(2)} ${stepped(2)} ${await awaited(2)}`;
    if (now !== last) console.log(now);
    last = now;
    await sleep(1);
  }
}
"#;

/// A module's constant that throws now does so where another file calls it by its name.
#[test]
fn a_constants_function_that_throws_now_is_caught_in_another_file() {
    let edits = [
        (
            "by",
            "=> i * 2;",
            "=> { if (i > 1) throw new RangeError(\"by\"); return i * 2; };",
            "-1 -1 2 2",
        ),
        (
            "steps",
            "{ yield n; }",
            "{ if (n > 1) throw new RangeError(\"steps\"); yield n; }",
            "4 4 -1 2",
        ),
        (
            "late",
            "=> n;",
            "=> { if (n > 1) throw new RangeError(\"late\"); return n; };",
            "4 4 2 -1",
        ),
    ];
    for (name, from, to, shown) in edits {
        // Last in its file: an edit that moves other definitions lowers the program whole anyway.
        let own = |l: &&str| l.contains(&format!("const {name} "));
        let (last, first): (Vec<&str>, Vec<&str>) = LIB.lines().partition(own);
        let whole = [first, last].concat().join("\n");
        let edited = whole.replacen(from, to, 1);
        assert_ne!(edited, whole, "{name}");
        let dir = TestDir::new();
        save(&dir.path().join("main.velt"), USES);
        save(&dir.path().join("lib.velt"), &whole);
        let env = [
            ("VELT_DEV_VERIFY", "1"),
            ("VELT_DEV_WARM", "1"),
            ("VELT_PREBUILT_HOOKS", "0"),
        ];
        let dev = Dev::start_with_env(dir.path(), &["-v"], &env);
        dev.wait_stdout(Mark::default(), "4 4 2 2")
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mark = dev.mark();
        save(&dir.path().join("lib.velt"), &edited);
        dev.wait_stdout(mark, shown)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        dev.wait_outcome(mark);
        let said = dev.stderr_since(mark);
        let why = said.iter().any(|l| l.contains("what can throw"));
        assert!(why || name == "steps", "{name}: {}", dev.transcript());
    }
}

/// Reads an array of an `any` through a view, in a program that makes no proxy until `MADE` does.
const VIEWED: &str = r#"function made(xs: any[]): any { return MADE; }
function first(xs: number[]): number { return xs[0]!; }
function read(): string {
  try { return "read" + first(made([7, 8] as any[]) as number[]); } catch (e) { return "caught"; }
}
"#;

/// The first proxy of the program is one more thing an array's view may run: what reads one says so from
/// then on. One of an object is none that a list of numbers can be behind.
#[test]
fn the_first_proxy_an_edit_makes_is_heard_of() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    let with = |made: &str| program(1, "a", "read()") + &VIEWED.replace("MADE", made);
    let trap = r#"new Proxy(xs, { get(o: any, k: any): any { if (k === "0") throw new RangeError("no"); return o[k]; } })"#;
    let object = format!(
        "xs.length > 9 ? {} : xs",
        trap.replacen("xs", "{} as any", 1)
    );
    let edits = [
        ("xs", "aread7"),
        (trap, "acaught"),
        (object.as_str(), "aread7"),
        (trap, "acaught"),
        ("xs", "aread7"),
    ];
    for (made, shown) in edits {
        let mark = dev.mark();
        save(&main, &with(made));
        dev.wait_stdout(mark, shown)
            .unwrap_or_else(|e| panic!("{made}: {e}"));
        dev.wait_outcome(mark);
        let said = dev.stderr_since(mark);
        let bad = said.iter().find(|l| l.contains("is not the cold one"));
        assert!(bad.is_none(), "{bad:?}");
    }
}

/// Tells a union's members apart in a function of its own, and the object behind it has another name.
/// (One with accessors keeps the tag it had when it was cast: that it may throw is never asked.)
const TOLD: &str = r#"type State = { kind: "on"; n: number } | { kind: "off"; n: number };
function told(s: State): string { return s.kind === "on" ? "on" : "off"; }
function asked(): string {
  const behind: any = { kind: "on", n: 1 };
  const state = behind as State;
  try { WRITE return told(state); } catch (e) { return "caught"; }
}
"#;

/// The first tag the program writes through another name makes every `match` on such a union ask for it:
/// it reads another object from then on.
#[test]
fn the_first_tag_an_edit_writes_is_heard_of() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    let dev = started(&dir);
    let with = |write: &str| program(1, "a", "asked()") + &TOLD.replace("WRITE", write);
    let edits = [
        ("", "aon"),
        (r#"behind.kind = "off";"#, "aoff"),
        ("", "aon"),
    ];
    for (write, shown) in edits {
        let mark = dev.mark();
        save(&main, &with(write));
        dev.wait_stdout(mark, shown)
            .unwrap_or_else(|e| panic!("{write}: {e}"));
        dev.wait_outcome(mark);
        let said = dev.stderr_since(mark);
        let bad = said.iter().find(|l| l.contains("is not the cold one"));
        assert!(bad.is_none(), "{bad:?}");
    }
}
