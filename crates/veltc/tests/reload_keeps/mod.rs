//! Under `velt dev` a line that keeps an argument is an edit like any other: who releases the argument doesn't
//! change with it (velt_vir `lower/param_attrs/lent.rs`), so the program goes on.

use super::*;

const RESTARTED: &str = "velt dev: restarted (";

/// Each way to be given an argument, with `line` in its body, called again and again with a value that is used after
/// the call too, one made for the call, and one twice in one call.
fn program(line: &str, two: &str) -> String {
    format!(
        "class Node {{ constructor(public name: string, public kids: Node[] = []) {{}} }}
const held: Node[] = [];
const texts: number[][] = [];
const first = new Node(\"first\");
function plain(n: Node, s: number[]): number {{ {line} return n.kids.length + s.length; }}
class Of {{
  of = 1;
  method(n: Node, s: number[]): number {{ {line} return n.kids.length + s.length + this.of; }}
  static make(n: Node, s: number[]): Of {{ {line} const o = new Of(); o.of = s.length; return o; }}
}}
function both(a: Node, b: Node): number {{ a.name = a.name.slice(0, 3) + b.name.length; {two} return a.kids.length; }}
function round(o: Of): string {{
  held.length = 0; texts.length = 0; first.kids.length = 0;
  held.push(first, first); texts.push([1], [held.length]);
  const mine = new Node(\"mine\"), text = [held.length, 9, 9];
  const n = plain(mine, text) + plain(new Node(\"made\"), [...text, 4]) + o.method(mine, text) + Of.make(mine, [7, 7, 7, 7, n0()]).of;
  const k = both(first, first) + both(mine, first) + both(first, new Node(\"other\"));
  return `${{n}} ${{k}} ${{mine.name}} ${{text.join(\"\")}} ${{held.map((h) => h.name).join()}} ${{texts.map((t) => t.join(\"\")).join()}}`;
}}
function n0(): number {{ return texts.length; }}
async function main() {{
  const o = new Of();
  while (true) {{ console.log(round(o)); await sleep(5); }}
}}
"
    )
}

#[test]
fn a_line_that_keeps_an_argument_is_swapped_in_and_out() {
    let dir = TestDir::new();
    let path = dir.path().join("main.velt");
    let keeps = "held.push(n); texts.push(s);";
    let plain = |k: usize| format!("16 {k} min4 299 fir5,fir5 1,2");
    let kept =
        |k: usize| format!("16 {k} min4 299 fir5,fir5,min4,made,min4,min4 1,2,299,2994,299,77775");
    save(&path, program("", ""));
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
    let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{e}"));
    for (line, two, prints) in [
        ("", "", plain(0)),
        (keeps, "", kept(0)),
        ("", "", plain(0)),
        ("", "a.kids.push(b);", plain(4)),
        (keeps, "a.kids.push(b);", kept(4)),
        ("", "", plain(0)),
    ] {
        let mark = dev.mark();
        save(&path, program(line, two));
        ok(dev.wait_stdout(mark, &prints));
        let said = dev.stderr_since(Mark::default());
        assert!(!said.iter().any(|l| l.contains(RESTARTED)), "{said:?}");
    }
}

/// Two arguments of one call are the same array, which the function changes by one of them. A build takes that where the
/// other one is kept, as the caller hands over a share of it, and refuses it where it is only read: so does `velt dev`.
#[test]
fn two_arguments_of_one_call_are_refused_as_in_a_build() {
    let dir = TestDir::new();
    let path = dir.path().join("main.velt");
    let program = |line: &str, by: u32| {
        format!(
            "const kept: number[][] = [];
function two(xs: number[], ys: number[]): void {{ xs.push(ys.length + {by}); {line} }}
function round(): string {{
  // (What the last round kept: the variable it was given is gone.)
  const was = kept[kept.length - 1].join();
  const v = [1];
  two(v, v);
  v.push(7);
  while (kept.length > 1) kept.shift();
  return was + \" \" + v.join() + \" \" + kept.map((k) => k.join()).join(\"|\");
}}
async function main() {{
  kept.push([0], [0]);
  while (true) {{ console.log(round()); await sleep(5); }}
}}
"
        )
    };
    let keeps = "kept.push(ys);";
    save(&path, program(keeps, 0));
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEBUG_ALLOC", "1")]);
    let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stdout(Mark::default(), "1,1,7 1,1,7 1,1,7"));
    for by in [1, 2] {
        let mark = dev.mark();
        save(&path, program("", by));
        ok(dev
            .wait_stderr(mark, "cannot use `v` here: this call may modify it")
            .map(drop));
        let mark = dev.mark();
        save(&path, program(keeps, by));
        let prints = [(); 3].map(|()| format!("1,{},7", 1 + by)).join(" ");
        ok(dev.wait_stdout(mark, &prints));
    }
    // (Long enough for what was kept to be used and dropped again.)
    let mark = dev.mark();
    ok(dev.wait_stdout_times(mark, "1,3,7 1,3,7 1,3,7", 20));
    let said = dev.stderr_since(Mark::default());
    for bad in [RESTARTED, "exited", "debug-alloc"] {
        assert!(!said.iter().any(|l| l.contains(bad)), "{said:?}");
    }
}

/// A string is its function's own to append to, as in a build: a share its caller kept would make each call copy the
/// text. So there the first line that keeps one still restarts, which shows that it is taken.
#[test]
fn a_string_is_taken_as_in_a_build() {
    let program = |of: &str, line: &str| {
        format!(
            "function add(s: {of}, t: string): {of} {{ {line} }}
async function main() {{
  let s: {of} = \"<\";
  for (let i = 0; i < 1000; i++) s = add(s, \"ab\");
  while (true) {{ console.log(`${{s}}`.length); await sleep(5); }}
}}
"
        )
    };
    for (of, line) in [
        ("string", "s += t; return s;"),
        ("string | null", "if (s !== null) s += t; return s;"),
        (
            "string | number",
            "if (typeof s === \"string\") s += t; return s;",
        ),
    ] {
        let dir = TestDir::new();
        let path = dir.path().join("main.velt");
        save(&path, program(of, "return `${s}${t}!`;"));
        let dev = Dev::start(dir.path(), &["-v"]);
        let ok = |r: Result<(), String>| r.unwrap_or_else(|e| panic!("{of}: {e}"));
        ok(dev.wait_stdout(Mark::default(), "3001"));
        let mark = dev.mark();
        save(&path, program(of, line));
        ok(dev.wait_stdout(mark, "2001"));
        // (Said once the new program runs, which may have printed by then.)
        let why = "restarted (the signature of add changed";
        ok(dev.wait_stderr(mark, why).map(drop));
    }
}
