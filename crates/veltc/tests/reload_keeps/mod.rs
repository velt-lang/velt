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
const texts: string[] = [];
const first = new Node(\"first\");
function plain(n: Node, s: string): number {{ {line} return n.kids.length + s.length; }}
class Of {{
  of = 1;
  method(n: Node, s: string): number {{ {line} return n.kids.length + s.length + this.of; }}
  static make(n: Node, s: string): Of {{ {line} const o = new Of(); o.of = s.length; return o; }}
}}
function both(a: Node, b: Node): number {{ a.name = a.name.slice(0, 3) + b.name.length; {two} return a.kids.length; }}
function round(o: Of): string {{
  held.length = 0; texts.length = 0; first.kids.length = 0;
  held.push(first, first); texts.push(first.name, \"t\" + held.length);
  const mine = new Node(\"mine\"), text = \"tx\" + held.length;
  const n = plain(mine, text) + plain(new Node(\"made\"), text + \"!\") + o.method(mine, text) + Of.make(mine, \"made\" + n0()).of;
  const k = both(first, first) + both(mine, first) + both(first, new Node(\"other\"));
  return `${{n}} ${{k}} ${{mine.name}} ${{text}} ${{held.map((h) => h.name).join()}} ${{texts.join()}}`;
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
    let plain = |k: usize| format!("16 {k} min4 tx2 fir5,fir5 fir5,t2");
    let kept = |k: usize| {
        format!("16 {k} min4 tx2 fir5,fir5,min4,made,min4,min4 fir5,t2,tx2,tx2!,tx2,made5")
    };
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
