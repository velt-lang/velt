//! Edits of plain expressions (velt_sema `kept_plain.rs`), which the finished program takes as it takes other
//! literals. `Differential` compares each version with a cold build.

use super::literals::taken;

const DRAWN: &str = "type Box = { x: number; y: number; on: boolean; name: string };
class Page {
  open = false;
  size = 3;
  wide(): boolean { return this.size > 3; }
  grow(by: number): number { if (this.open) { this.size += by * 2; } return this.size - by; }
}
const LIMIT = { most: 10, on: true };
function shown(b: Box, n: number, add: number): string {
  let left = b.x + n;
  while (left > 10) left -= 3;
  const at = b.on && n > 2 ? `on ${left * 2}` : \"off\";
  if (b.name == \"a\" || add < 1) return at;
  const each = [1, 2, 3].map((v) => v * n + b.y);
  const kept = [4, 5].filter((v) => v > n && b.on);
  return `${at} ${each.join()} ${kept.length} ${LIMIT.most - n}`;
}
function main() {
  const p = new Page();
  p.open = true;
  const b = { x: 7, y: 4, on: true, name: \"b\" };
  console.log(p.wide(), p.grow(4), p.wide());
  for (let n = 0; n < 6; n++) console.log(shown(b, n, 2));
}
";

#[test]
fn an_operator_a_term_and_a_variable_are_plain_edits() {
    let edits = [
        ("this.size > 3", "this.size >= 3"),
        ("this.size >= 3", "!(this.size * 2 < 7 - 1)"),
        ("by * 2", "by * 2 + 1"),
        ("this.size - by", "by - this.size / 2"),
        ("b.x + n", "(b.x - 1) * n + add"),
        ("left > 10", "left > 10 + add"),
        ("left * 2", "left"),
        ("b.on && n > 2 ?", "!b.on || add == n ?"),
        (
            "b.name == \"a\" || add < 1",
            "b.name != \"b\" && !(add * 3 >= 1)",
        ),
        ("v * n + b.y", "v + n * b.y - 1"),
        ("v > n && b.on", "!(v <= n * 2) || !b.on"),
        ("LIMIT.most - n", "n * LIMIT.most"),
        ("n < 6", "n * 2 < 6"),
        // And back, in one save.
        ("!b.on || add == n ?", "b.on && n > 2 ?"),
    ];
    assert_eq!(taken(DRAWN, &edits), vec![true; edits.len()]);
}

/// What another read, a call, a conversion, a closure's capture or a new variable tells the passes.
#[test]
fn what_tells_the_program_something_is_no_plain_edit() {
    for edit in [
        // Another field, one read no longer, and one of the module's.
        ("this.size > 3", "this.size > 3 && this.open"),
        ("b.on && n > 2 ?", "n > 2 ?"),
        ("b.x + n", "b.y + n"),
        ("b.x + n", "b.x + n + LIMIT.most"),
        ("LIMIT.most - n", "n"),
        // A capture more.
        ("v > n && b.on", "v > n && b.on && add > 1"),
        ("v * n + b.y", "v * n + b.y + add"),
        // A call.
        ("left * 2", "kind(left)"),
        // Always true: what runs is another.
        ("left > 10", "true"),
        ("if (this.open)", "if (true)"),
        // A variable more.
        ("let left = b.x + n;", "const w = b.x; let left = w + n;"),
    ] {
        let src = DRAWN.replace(
            "function main",
            "function kind(n: number): number { return n + 1; }\nfunction main",
        );
        // (`while (true)` never ends.)
        let src = src.replace("left -= 3;", "{ left -= 3; if (left < 0) break; }");
        assert_eq!(taken(&src, &[edit]), [false], "{edit:?}");
    }
}

/// An integer's sum can fail, and so can its quotient: whether a function throws is what its callers ask.
#[test]
fn an_integer_that_may_fail_is_no_plain_edit() {
    let src = "function part(a: i32, b: i32): i32 { return a + b; }
function less(a: i32, b: i32): boolean { return a < b; }
function main() { console.log(part(6, 3), less(1, 2)); }
";
    assert_eq!(taken(src, &[("a + b", "a / b")]), [false]);
    assert_eq!(taken(src, &[("a + b", "a % 0")]), [false]);
    let edits = [
        ("a < b", "a >= b"),
        ("a + b", "a * b - 7"),
        ("a * b - 7", "(a + 2147483647) % 10 + b / 2"),
    ];
    assert_eq!(taken(src, &edits), [true; 3]);
}

/// What a task changes and another reads is said of the variables read, where they are read.
#[test]
fn a_captured_variable_stays_where_it_is_read() {
    let src = "async function main() {
  let n = 1;
  let m = 2;
  const add = () => { n += m; return n > 1; };
  const own = m * 2;
  console.log(add(), n + own, own > 2);
}
";
    let edits = [
        ("n > 1", "n * 2 > 1"),
        ("n + own", "own - n"),
        ("own > 2", "own * own > 20"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
    assert_eq!(taken(src, &[("own > 2", "own > n")]), [false]);
    assert_eq!(taken(src, &[("n + own", "own")]), [false]);
}

/// An edit that is an error is told as the check of the whole program tells it, and the next one is right again.
#[test]
fn an_expression_of_another_type_is_reported() {
    use super::differential::{Differential, Reload};
    let src =
        "function f(a: number): number { return a + 1; }\nfunction main() { console.log(f(2)); }\n";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &src.replace("a + 1", "a > 1"))]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
    let out = d.reload(&[("main.velt", &src.replace("a + 1", "a * 3"))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
}

const STYLED: &str = "type Style = { gap?: number; pad?: number; left?: number; bold?: boolean; tag?: string; name: string };
type Told = { a: number; b?: number; c?: number };
function shown(s: Style): string { return `${s.gap ?? -1} ${s.pad ?? -1} ${s.left ?? -1} ${s.bold ?? false} ${s.tag ?? \"-\"} ${s.name}`; }
function listed(t: Told): string { return Object.keys(t).join() + JSON.stringify(t); }
function box(s: Style, wide: number): string { return shown(s) + wide; }
const Page = [(n: number): string => box({ gap: 10, name: \"top\" }, n), (n: number): string => box({ left: n, name: \"side\" }, 2)];
function row(n: number): string {
  const more = n * 2;
  const all: Told = { a: n, b: 1, c: 2 };
  return listed({ a: n, c: more }) + listed(all);
}
function main() { for (const p of Page) console.log(p(3), row(4)); }
";

/// A property more in a style, one less, and another value: a plain value given an optional field of a literal.
#[test]
fn a_plain_value_in_an_optional_field_is_a_plain_edit() {
    let edits = [
        ("{ gap: 10, name", "{ gap: 10, pad: 4, name"),
        (
            "pad: 4, name",
            "pad: 4 + 2 * 3, bold: true, tag: \"x\", name",
        ),
        ("left: n, name", "pad: n * 2, left: n + 1, name"),
        (
            "{ gap: 10, pad: 4 + 2 * 3, bold: true, tag: \"x\", name",
            "{ name",
        ),
        ("{ name: \"top\"", "{ gap: 10, name: \"top\""),
        // Listed by `Object.keys` and `JSON.stringify`, in the order they have.
        ("{ a: n, c: more }", "{ a: n, b: 5, c: more }"),
        ("{ a: n, b: 5, c: more }", "{ a: n, c: more + 1 }"),
        ("{ a: n, c: more + 1 }", "{ a: n }"),
    ];
    assert_eq!(taken(STYLED, &edits), vec![true; edits.len()]);
}

/// Another order of the keys, a value of the module's or of an object, one that may be none, and a field of an object
/// type of its own are news.
#[test]
fn what_a_literal_gives_otherwise_is_no_plain_edit() {
    let src = STYLED.replace("const Page", "const WIDE = { most: 3 };\nconst Page");
    for edit in [
        ("{ gap: 10, name", "{ gap: 10, pad: WIDE.most, name"),
        ("{ gap: 10, name", "{ gap: 10, pad: undefined, name"),
        ("b: 1, c: 2 }", "c: 2 }"),
        ("{ left: n, name", "{ left: n, tag: `${n}`, name"),
    ] {
        let want = edit.0.starts_with("b: 1");
        assert_eq!(taken(&src, &[edit]), [want], "{edit:?}");
    }
    let mut d = super::differential::Differential::start(&[("main.velt", STYLED)]).expect("builds");
    for (from, to) in [
        (
            "{ gap: 10, name: \"top\" }",
            "{ gap: 10, name: \"top\", pad: 4 }",
        ),
        ("{ a: n, c: more }", "{ c: more, a: n }"),
    ] {
        d.reload(&[("main.velt", &STYLED.replacen(from, to, 1))]);
        assert_eq!(d.literals, 0, "{to}");
        d.reload(&[("main.velt", STYLED)]);
        d.literals = 0;
    }
}

/// Lengths, the module's numbers, and a proxy's fields, whose traps may throw: the same reads as before.
#[test]
fn a_length_a_module_s_number_and_a_proxy_s_field_are_plain_reads() {
    let src = "type Props = { page: string; at: number; on: boolean };
let opened = 1;
const LIMIT = 4;
class Bad extends Error {}
function side(p: Props, name: string): string {
  try {
    if (p.page === name && p.at > 1) return \"here\";
    return p.on ? \"on\" : \"off\";
  } catch (e) { return e instanceof Bad ? \"bad\" : \"?\"; }
}
function many(xs: number[], s: string): string {
  if (xs.length > 2) return `${xs.length * 2} ${s.length + opened}`;
  opened += 1;
  return `${LIMIT - opened}`;
}
function main() {
  const p = new Proxy<Props>({ page: \"a\", at: 2, on: true }, {
    get: (t, k, r) => { if (k === \"at\" && opened > 1) throw new Bad(); return Reflect.get(t, k, r); },
  });
  console.log(side(p, \"a\"), many([1, 2, 3], \"text\"), many([1], \"\"), side(p, \"a\"), side(p, \"b\"));
}
";
    let edits = [
        (
            "p.page === name && p.at > 1",
            "p.at * 2 > 3 && p.page !== name",
        ),
        (
            "p.at * 2 > 3 && p.page !== name",
            "p.page === name || p.at < 1",
        ),
        ("xs.length > 2", "xs.length * 2 >= 4"),
        ("xs.length * 2}", "xs.length - 1}"),
        ("s.length + opened", "opened * s.length"),
        ("LIMIT - opened", "opened + LIMIT * 2"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
    assert_eq!(
        taken(src, &[("p.page === name && p.at > 1", "p.page === name")]),
        [false]
    );
    assert_eq!(taken(src, &[("s.length + opened", "s.length")]), [false]);
}

/// A comparison of what may be none, which the check makes a match, and an argument of a spawned call: one that is
/// worked out holds nothing of the object it came from, one that is read there may.
#[test]
fn a_comparison_of_what_may_be_none_is_a_plain_edit() {
    let src = "type Told = { at: number; name: string | null };
function same(a: Told, b: string | null, n: number | null): string {
  if (a.name === b) return \"same\";
  const k = [1, 2].filter((x) => x === n);
  return `${k.length}`;
}
async function later(n: number): Promise<number> { await null; return n * 2; }
async function main() {
  const t: Told = { at: 4, name: \"x\" };
  console.log(same(t, \"x\", 1), same(t, null, null), same({ at: 1, name: null }, null, 2));
  console.log(await spawn(later(t.at + 1)));
}
";
    let edits = [
        ("a.name === b", "a.name !== b"),
        ("x === n", "x !== n"),
        ("t.at + 1", "t.at * 3 - 1"),
        ("a.name !== b", "a.name === b"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
    assert_eq!(taken(src, &[("t.at + 1", "t.at")]), [false]);
}

/// A function that tells a union's members apart by assertions has a copy for the calls that say which member they
/// pass (velt_sema `call_copies.rs`): it changes with the function. What a copy was cut by is in none of it.
#[test]
fn a_copy_for_some_calls_changes_with_its_function() {
    let src = "let turns = 1;
class Odd { get value(): number { if (turns > 2) { throw new Error(\"no\"); } return 1; } }
function read(x: any): number { return x.value; }
type Told = { a: number; b?: number };
class At { x: number; constructor(x: number) { this.x = x; } }
function add(v: number | At, n: number, y?: number): string {
  if (y !== undefined) {
    const at = v as At;
    const t: Told = { a: n };
    return `${at.x + 200} ${JSON.stringify(t)}`;
  }
  const m = v as number;
  const ok = (typeof v === \"number\" ? true : false) || n > 7;
  return `${m + 200} ${n * 2 > 5} ${ok}`;
}
function sum(n: number): string { return add(n, 2) + add(new At(n), 3, 4); }
try { console.log(read(new Odd()), sum(1), add(2, 3)); } catch (e) { console.log(\"caught\"); }
";
    let built = super::differential::Differential::start(&[("main.velt", src)]).expect("builds");
    let (program, _) = built.last.as_ref().expect("a program");
    let copies = (program.funcs.iter()).filter(|f| f.symbol.contains("add_23_21"));
    assert_eq!(copies.count(), 2, "one for each kind of call");
    let edits = [
        ("m + 200", "m * 200"),
        ("n * 2 > 5", "n * 3 <= 6"),
        ("at.x + 200", "at.x * 200 - n"),
        ("{ a: n }", "{ a: n, b: 4 }"),
        ("* 200} ${n", "* 300} ${n + 1 - 1"),
        ("n > 7", "n > 1"),
        ("{ a: n, b: 4 }", "{ a: n }"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
    // What runs in the copy may have been decided by it.
    assert_eq!(taken(src, &[("true : false", "false : false")]), [false]);
    let said = src.replace(
        "return `${m + 200}",
        "const all = [n > 1, true];\n  return `${all.join()}",
    );
    assert_eq!(taken(&said, &[("n > 1, true", "n > 1, n < 4")]), [false]);
}
