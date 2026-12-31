//! Edits of literals alone (velt_sema `kept_literals.rs`): the finished program of the version
//! before gets the new values, no pass run again. `Differential` compares each version with a cold
//! build.

use super::bodies::{gallery, gallery_with};
use super::differential::{refused, reloads, Differential, Reload};
use super::golden;

/// `src` with each of `edits` made on top of the one before, reloaded; how many were taken as
/// edits of literals alone, one entry for each.
pub(super) fn taken(src: &str, edits: &[(&str, &str)]) -> Vec<bool> {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let mut now = src.to_string();
    let mut out = vec![];
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let before = d.literals;
        let reloaded = d.reload(&[("main.velt", &now)]);
        assert!(matches!(reloaded, Reload::Warm), "{to}: {reloaded:?}");
        if d.literals == before {
            // What a failed comparison of the answers goes by.
            let why = d.kept.as_ref().and_then(|k| k.more_than_literals());
            println!("{to}: {}", why.unwrap_or_default());
        }
        out.push(d.literals > before);
    }
    out
}

/// The last function of its file, whose length may change.
const DRAWN: &str = "type Box = { x: number; label: string; tags: string[] };
function own(s: string, n: number): string { return s + n; }
function main() {
  const draw = (n: number): string => `at ${n * 10} of ${100}`;
  const boxes: Box[] = [{ x: 1, label: \"one\", tags: [\"a\", \"b\"] }];
  let size = 12;
  size += 3;
  if (size > 20) throw new Error(\"too big\");
  console.log(own(\"width \", 40), draw(size), JSON.stringify(boxes));
}
";

#[test]
fn a_value_only_the_program_sees_is_a_literal_edit() {
    let edits = [
        ("* 10", "* 20"),
        ("${100}", "${1000}"),
        (" of ", " out of "),
        ("x: 1", "x: 250"),
        ("\"one\"", "\"the first one\""),
        ("\"b\"", "\"\""),
        ("size = 12", "size = 9"),
        ("size += 3", "size += 4"),
        ("\"width \", 40", "\"w=\", 4"),
        ("> 20", "> 30"),
    ];
    assert_eq!(taken(DRAWN, &edits), vec![true; edits.len()]);
}

/// Literal edits before and after another edit of the same body, and in two functions by turns:
/// each is compared with the version before it, not with the kept check.
#[test]
fn literal_edits_mix_with_others() {
    let edits = [
        ("* 10", "* 20"),
        ("size += 3;", "size += 3; size -= 1;"),
        ("size -= 1", "size -= 2"),
        ("size -= 2;", ""),
        ("* 20", "* 10"),
        ("size = 12", "size = 13"),
    ];
    let want = [true, false, true, false, true, true];
    assert_eq!(taken(DRAWN, &edits), want);
    let two = "function a(): number { return 1; }
function b(): string { return \"b\"; }
function main() { console.log(a(), b()); }
";
    let edits = [
        ("return 1", "return 2"),
        ("\"b\"", "\"c\""),
        ("return 2", "return 1"),
        ("\"c\"", "\"b\""),
    ];
    assert_eq!(taken(two, &edits), vec![true; 4]);
}

/// In the functions a module constant or a static field is made of.
#[test]
fn a_literal_in_the_function_of_a_constant_is_a_literal_edit() {
    let src = "function twice(f: () => number): () => number { return () => f() * 2; }
class C { static readonly at = (x: number): string => `at ${x + 1}`; }
const LIMIT = 10;
const near = (n: number): string => `near ${n * 3}`;
const doubled = twice(() => { let n = 4; return n; });
function main() { console.log(C.at(1), near(LIMIT), doubled()); }
";
    let edits = [
        ("n * 3", "n * 5"),
        ("near $", "very near $"),
        ("let n = 4", "let n = 44"),
        ("x + 1", "x + 2"),
        ("`at $", "`is at $"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
}

/// The value of a constant itself, written into the code that reads it or made by a function of its
/// own, also one computed of it and one a text is put together with; also where its length moves
/// what follows it in the same initializer.
#[test]
fn the_value_of_a_constant_is_a_literal_edit() {
    let src = "const COLOR = \"#fff\";
const GAP = 18;
const WIDE = GAP * 2;
const LOW = -4;
const BASE = \"/api\";
const USERS = BASE + \"/users\";
type Card = { color: string; pad: number; note: string; on: () => string };
const CARD: Card = { color: COLOR, pad: 5, note: \"n\", on: () => `on ${GAP}` };
class Theme { static readonly margin = 3; }
function draw(c: Card, n: number): string { return c.color + \" \" + n + \" \" + c.note + c.on(); }
function users(): string { return `${BASE}/users ` + USERS; }
function wide(): number { return WIDE + Theme.margin - LOW; }
function main() { console.log(draw(CARD, GAP), users(), wide(), CARD.pad); }
";
    let edits = [
        ("\"#fff\"", "\"#123456\""),
        ("GAP = 18", "GAP = 20"),
        ("GAP * 2", "GAP * 30"),
        ("LOW = -4", "LOW = -400"),
        ("\"/api\"", "\"/api/v2\""),
        ("\"/users\";", "\"/people\";"),
        ("pad: 5", "pad: 5000"),
        ("note: \"n\"", "note: \"noted\""),
        ("`on $", "`turned on $"),
        ("margin = 3", "margin = 33"),
        ("\"#123456\"", "\"#fff\""),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
}

/// A text between tags is one as a text in quotes is: with an entity, over several lines (which JSX
/// joins), before and after values, and where it moves what comes after it in its element.
#[test]
fn a_text_between_tags_is_a_literal_edit() {
    let app = "import { component, Card } from \"kit\";
export const Buttons = component(({ signal }) => {
  const count = signal(1);
  const items = [\"one\", \"two\"];
  return () => (
    <div>
      <h1>Buttons</h1>
      <Card title=\"Primary\" />
      <p>{count.value} clicks &amp; more</p>
      <ul>{items.map((x) => <li>- {x?.trim()} -</li>)}</ul>
      <p>a long text
        over two lines</p>
      {count.value > 0 ? <span>some</span> : <span>none</span>}
    </div>
  );
});
export const Links = component(({ signal, name }) => {
  const seen = signal(5);
  return () => <span class={name}>Links: {seen.value}</span>;
});
export function last(xs: number[]): number { return xs[2]; }
";
    let mut d = gallery(app);
    let mut now = app.to_string();
    for (from, to) in [
        (">Buttons<", ">All of the buttons<"),
        (" clicks &amp; more", " clicks &lt; none"),
        ("clicks &lt; none", "times"),
        (">- {x", ">* {x"),
        (">* {x", ">item: {x"),
        ("a long text\n", "a longer text\n"),
        ("over two lines", "over\n        three lines"),
        ("<span>some</span>", "<span>quite some</span>"),
        (">Links: ", ">Where to go: "),
        ("\"Primary\"", "\"The first\""),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let before = d.literals;
        let out = d.reload(&[("buttons.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(d.literals, before + 1, "{to}");
    }
}

/// The function that lists the keys of what is spread into an element is the program's, made for the
/// first body that has such a spread: that one checked again makes it again as it was, where its
/// spread is now. So is the one written by then, for objects with keys their type lacks, while its
/// spread stays where it was.
#[test]
fn an_edit_beside_a_spread_into_an_element_reloads_warm() {
    let app = |attrs: &str| {
        format!(
            "import {{ component }} from \"kit\";
type Attrs = {{ class?: string; title?: string }};
function wide(n: number): string {{ return \"w\" + n; }}
export const Buttons = component(({{ signal }}) => {{
  const count = signal(1);
  console.log(wide(10));
  {attrs}
  return () => <p {{...attrs}}>{{count.value}} clicks</p>;
}});
export const Links = component(({{ signal, name }}) => {{
  const seen = signal(5);
  const attrs: Attrs = {{ class: name }};
  return () => <span {{...attrs}}>Links: {{seen.value}}</span>;
}});
export function last(xs: number[]): number {{ return xs[2]; }}
"
        )
    };
    let plain = "const attrs: Attrs = { class: \"a\" };";
    let more = "const attrs = { class: \"a\", id: \"b\" } as any as Attrs;";
    let edits = [
        ("wide(10)", "wide(12)"),
        ("Links: ", "Where to go: "),
        ("wide(12)", "wide(9)"),
        ("console.log(wide(9));", "console.log(wide(9), \"more\");"),
        ("<span {...attrs}>", "<span class={attrs.class}>"),
        ("<span class={attrs.class}>", "<span {...attrs}>"),
    ];
    for (attrs, warm) in [(plain, 6), (more, 2)] {
        let mut now = app(attrs);
        let mut d = gallery(&now);
        for (from, to) in &edits[..warm] {
            assert!(now.contains(from), "{from}");
            now = now.replacen(from, to, 1);
            let before = d.literals;
            let out = d.reload(&[("buttons.velt", &now)]);
            assert!(matches!(out, Reload::Warm), "{attrs} {to}: {out:?}");
            let literals = !to.contains("more") && !to.contains("<span");
            assert_eq!(d.literals > before, literals, "{attrs} {to}");
        }
    }
}

/// The one body with such a spread without it, and with it again: the program then has less or more of
/// std, so each is refused, or is the cold program (`Differential`).
#[test]
fn a_spread_into_an_element_goes_and_comes_back() {
    let app = "import { component } from \"kit\";
type Attrs = { class?: string; title?: string };
export const Buttons = component(({ signal }) => {
  const count = signal(1);
  const attrs: Attrs = { class: \"a\" };
  return () => <p {...attrs}>{count.value} clicks</p>;
});
export const Links = component(({ signal, name }) => () => <span>{name}</span>);
export function last(xs: number[]): number { return xs[2]; }
";
    let mut d = gallery(app);
    let without = app.replace("<p {...attrs}>", "<p class={attrs.class}>");
    for now in [&without, app, &without] {
        let out = d.reload(&[("buttons.velt", now)]);
        refused(&[out], "the edit ");
    }
}

/// The same with the first body that has such a spread in another file than the one edited, and the
/// two edited in turn.
#[test]
fn elements_with_a_spread_in_two_files_reload_warm() {
    let mut kinds = "import { component } from \"kit\";
export type Attrs = { class?: string; title?: string };
export function wide(n: number): string { return \"w\" + n; }
export const First = component(({ signal }) => {
  const attrs: Attrs = { class: \"a\" };
  return () => <p {...attrs}>{wide(20)}</p>;
});
"
    .to_string();
    let mut app = "import { component } from \"kit\";
import { Attrs, First, wide } from \"./kinds\";
export const Buttons = component(({ signal }) => {
  const attrs: Attrs = { title: \"t\" };
  console.log(wide(10));
  return () => <p {...attrs}>{First()}</p>;
});
export const Links = component(({ signal, name }) => () => <span>{name}</span>);
export function last(xs: number[]): number { return xs[2]; }
"
    .to_string();
    let mut d = gallery_with(&app, &[("kinds.velt", &kinds)]);
    for (file, from, to) in [
        ("buttons.velt", "wide(10)", "wide(11)"),
        ("kinds.velt", "wide(20)", "wide(21)"),
        ("kinds.velt", "\"a\"", "\"a longer one\""),
        ("buttons.velt", "\"t\"", "\"another title\""),
        ("kinds.velt", "wide(21)", "wide(2)"),
    ] {
        let text = if file == "kinds.velt" {
            &mut kinds
        } else {
            &mut app
        };
        assert!(text.contains(from), "{from}");
        *text = text.replacen(from, to, 1);
        let out = d.reload(&[(file, text)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
    }
}

/// A function made for a cast has the place of the cast, which a longer text before it moves: the
/// line tables are compared with a cold build's.
#[test]
fn the_function_of_a_cast_after_an_edited_text_moves_with_it() {
    let src = "interface Module { default: () => string; [key: string]: any; }
function pick(m: Module): string { return \"a\" + m.default(); }
function main() { console.log(pick({ default: () => \"d\", x: 1 })); }
";
    let edits = [("\"a\"", "\"a longer one\""), ("\"a longer one\"", "\"\"")];
    assert_eq!(taken(src, &edits), [true, true]);
}

/// The names of hidden locals have the place in them that they are made for: one after an edited
/// text is named by where that place is now.
#[test]
fn a_hidden_local_after_an_edited_text_moves_with_it() {
    let src = "class Box { n = 1; next(): Box | null { return null; } }
function tell(b: Box | null, xs: number[] | null): string {
  const head = \"a\";
  const n = b?.next()?.n ?? 2;
  const { length } = xs?.map((x) => x + n) ?? [];
  let sum = 0;
  for (const [k, v] of new Map([[1, 2]])) sum += k + v;
  return head + n + length + sum;
}
function main() { console.log(tell(new Box(), [1]), tell(null, null)); }
";
    let edits = [
        ("\"a\"", "\"a longer one\""),
        ("?? 2", "?? 20"),
        ("x + n", "x + n + 1"),
        ("\"a longer one\"", "\"\""),
    ];
    assert_eq!(taken(src, &edits), [true; 4]);
}

/// A constant's value that the check, a pass or lowering reads where the constant is named: the
/// program is made again.
#[test]
fn a_constant_the_compiler_reads_is_no_literal_edit() {
    for (value, to, body) in [
        (
            "\"a\"",
            "\"b\"",
            "const o: any = { a: 1, b: 2 }; console.log(o[K]);",
        ),
        ("0", "1", "const t = [1, 2]; console.log(t[K]);"),
        ("\"%s\"", "\"%o\"", "console.log(K, \"x\");"),
        ("\"-\"", "\"+\"", "console.log(\"x\".padStart(3, K));"),
    ] {
        let src = |v: &str| format!("const K = {v};\nfunction main() {{ {body} }}\n");
        let mut d = Differential::start(&[("main.velt", &src(value))]).expect("the program builds");
        let _ = d.reload(&[("main.velt", &src(to))]);
        assert_eq!(d.literals, 0, "{body}");
    }
}

/// A warning elsewhere in the program is given again with the new values (`Differential` compares
/// what each version says too), and one that an edit ended is not.
#[test]
fn a_program_that_warns_takes_literal_edits() {
    let src = "function main() { console.log(f(), g()); }
function f(x?: number): number {
  if (x === null) return 1;
  return x ?? 0;
}
function g(): number { return 2; }
";
    let edits = [
        ("return 2", "return 30"),
        ("return 30", "return 3 + 4"),
        ("3 + 4", "3 + 5"),
        (
            "if (x === null) return 1;",
            "if (x === undefined) return 1;",
        ),
        ("3 + 5", "2 + 5"),
        ("x ?? 0", "x ?? 9"),
    ];
    assert_eq!(taken(src, &edits), [true, true, true, false, true, true]);
}

/// An error at run time that names a place in the edited body (a closure that changes what it
/// captured, gone to another task) names where it is now.
#[test]
fn a_place_in_the_text_of_an_error_moves_with_the_body() {
    let src = golden("timer_captures");
    let above = "const k: Ctr = new CC();";
    let edits = [
        (above, "const k: Ctr = new CC();\n  // a line"),
        ("length == 4", "length == 3"),
    ];
    assert_eq!(taken(&src, &edits), [true, true]);
}

/// A literal the check or a pass reads: a key, an index, a pattern, a format, a literal type, an
/// argument of std's. The program is made again.
#[test]
fn a_literal_the_compiler_reads_is_no_literal_edit() {
    let bodies = [
        (
            "const o: any = { a: 1, b: 2 }; console.log(o[\"a\"]);",
            "o[\"a",
            "o[\"b",
        ),
        (
            "const o = { a: 1, b: 2 }; console.log(\"a\" in o);",
            "\"a\" in",
            "\"b\" in",
        ),
        (
            "const t: [number, number] = [1, 2]; console.log(t[0]);",
            "t[0",
            "t[1",
        ),
        ("console.log(\"%s\", \"x\");", "%s", "%o"),
        (
            "switch (Math.sign(3)) { case 1: console.log(\"p\"); }",
            "case 1",
            "case 2",
        ),
        (
            "const k: \"a\" | \"b\" = \"a\"; console.log(k);",
            "= \"a\"",
            "= \"b\"",
        ),
        ("console.log(\"x\".padStart(3, \"-\"));", "\"-", "\"+"),
    ];
    for (body, from, to) in bodies {
        let src = format!("function main() {{ {body} }}\n");
        let mut d = Differential::start(&[("main.velt", &src)]).expect("the program builds");
        assert!(src.contains(from), "{from}");
        // Warm or refused: `Differential` compares a warm one with the cold build.
        let _ = d.reload(&[("main.velt", &src.replacen(from, to, 1))]);
        assert_eq!(d.literals, 0, "{body}");
    }
}

/// What is given to a function value is free, whatever function it is: a parameter, a member, a
/// variable, one of std's (those a call by its name compiles by what they are given are no values).
#[test]
fn a_literal_given_to_a_function_value_is_a_literal_edit() {
    let src = "type Kit = { signal: (value: number) => { value: number }; later: (run: () => void, ms: number) => void };
const setup = (run: (kit: Kit) => string): string =>
  run({ signal: (value) => ({ value }), later: (run, ms) => { if (ms > 0) run(); } });
const App = setup(({ signal, later }) => {
  const count = signal(1);
  later(() => { count.value += 1; }, 1500);
  return `${count.value} clicks`;
});
function shown(show: (s: string) => number): number { return show(\"12\") + show(\"x\"); }
function main() {
  const read: (s: string) => number = parseFloat;
  const pad: (n: number, fill: string) => string = (n, fill) => \"x\".padStart(n, fill);
  console.log(App, read(\"1.5\"), shown(read), pad(3, \"-\"));
}
";
    let edits = [
        ("signal(1)", "signal(22)"),
        ("1500", "250"),
        ("signal(22)", "signal(3)"),
        ("read(\"1.5\")", "read(\"length\")"),
        ("show(\"12\")", "show(\"size\")"),
        ("pad(3, \"-\")", "pad(5, \"+\")"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
}

/// So is what is given to a method that is called by its object's table: the first value of a signal, as a UI
/// library hands `signal` on, whether as a method or as a member that holds a generic function.
#[test]
fn a_literal_given_to_a_method_of_an_object_is_a_literal_edit() {
    let src = "function make<T>(value: T): { value: T } { return { value }; }
interface Kit { signal<T>(value: T): { value: T }; named(name: string, size: number): string; }
class Own implements Kit {
  signal<T>(value: T): { value: T } { return { value }; }
  named(name: string, size: number): string { return name.repeat(size); }
}
class Louder extends Own { override named(name: string, size: number): string { return super.named(name.toUpperCase(), size); } }
type Given = { make: typeof make; kit: Kit };
const setup = (run: (given: Given) => string): string => run({ make, kit: new Louder() });
const App = setup(({ make, kit }) => {
  const count = make(0);
  const text = kit.signal(\"none\");
  return `${count.value} ${text.value}`;
});
function drawn(kit: Kit, own: Own): string {
  const open = kit.signal<i64>(0);
  open.value += 2;
  return `${open.value} ${kit.named(\"a\", 2)} ${own.named(\"b\", 1)}`;
}
function main() { console.log(App, drawn(new Own(), new Louder())); }
";
    let edits = [
        ("make(0)", "make(5)"),
        ("\"none\"", "\"length\""),
        ("signal<i64>(0)", "signal<i64>(12)"),
        ("named(\"a\", 2)", "named(\"key\", 3)"),
        ("named(\"b\", 1)", "named(\"bb\", 0)"),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
}

/// Through the table of a class of std's, a text may be a key: it is compared. So is what a method of a type
/// parameter is given, which is called directly once the type is known, and another object the method is of.
#[test]
fn a_key_given_to_a_method_of_std_s_class_is_no_literal_edit() {
    let src = "class Loud extends Map<string, number> { override get(key: string): number | undefined { return key.length; } }
interface At { at(i: number): number; }
class Twice implements At { at(i: number): number { return i * 2; } }
function read(m: Map<string, number>, n: Map<string, number>): string { return `${m.get(\"a\")} ${n.size}`; }
function nth<T extends At>(xs: T): number { return xs.at(1); }
function main() { const m = new Map<string, number>([[\"a\", 1], [\"b\", 2]]); console.log(read(m, new Loud()), read(new Loud(), m), nth(new Twice())); }
";
    let edits = [
        ("m.get(\"a\")", "m.get(\"b\")"),
        ("xs.at(1)", "xs.at(2)"),
        ("m.get(", "n.get("),
    ];
    assert_eq!(taken(src, &edits), [false; 3]);
}

/// A value that is read before the program runs is named, with what reads it (`velt dev -v`).
#[test]
fn a_literal_that_is_not_free_is_named_with_its_reader() {
    let src = "interface At { at(i: number): number; }
class Twice implements At { at(i: number): number { return i * 2; } }
function nth<T extends At>(xs: T): number { return xs.at(1); }
function main() {
  const o: any = { a: 1, b: 2 };
  const count = 5;
  console.log(\"x\".padStart(3, \"-\"), o[\"a\"], nth(new Twice()), count);
}
";
    for (from, to, says) in [
        ("\"-\"", "\"+\"", "\"+\" was \"-\": it is given to `"),
        ("o[\"a\"]", "o[\"b\"]", "\"b\" was \"a\": "),
        ("at(1)", "at(7)", "7 was 1: it is given to the method `at`"),
    ] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        // (With one that is free changed beside it.)
        let edited = src.replacen(from, to, 1).replace("count = 5", "count = 6");
        let out = d.reload(&[("main.velt", &edited)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        let why = d.kept.as_ref().and_then(|k| k.more_than_literals());
        let why = why.unwrap_or_default();
        assert!(why.contains(says), "{to}: {why}");
    }
}

/// A number given to one of std's functions is free, a text is not.
#[test]
fn a_number_given_to_a_function_of_std_is_a_literal_edit() {
    let src = "async function main() {
  const xs = [5, 6, 7, 8];
  const done = new Promise<string>((ok) => { setTimeout(() => ok(\"later\"), 20); });
  console.log(\"x\".padStart(3, \"-\"), (1.23456).toFixed(2), xs.slice(1, 3), \"abcdef\".substring(2, 4));
  console.log(xs.indexOf(7), \"a,b\".split(\",\", 1), xs.at(-1), await done);
}
";
    let free = [
        ("20)", "3)"),
        ("padStart(3", "padStart(12"),
        ("toFixed(2)", "toFixed(4)"),
        ("slice(1, 3)", "slice(2, 4)"),
        ("substring(2, 4)", "substring(0, 1)"),
        ("indexOf(7)", "indexOf(55)"),
    ];
    assert_eq!(taken(src, &free), vec![true; free.len()]);
    assert_eq!(taken(src, &[("\"-\"", "\"+\"")]), [false]);
}

/// A literal given to a field that had it is no change, and another one is: a program that changes
/// what it handed to a task doesn't build. The constructor's literal is what the field had.
#[test]
fn a_literal_a_field_may_have_already_is_no_literal_edit_beside_a_task() {
    let src = "class C { n: number = 1; id: number; constructor() { this.id = 1; this.n = 5; } }
async function f(c: C): Promise<number> { await sleep(1); return c.id; }
async function round(): Promise<string> {
  const c = new C();
  const t = spawn(f(c));
  c.id = 1;
  return `task saw ${await t} main has ${c.id}`;
}
async function main() { console.log(await round()); }
";
    for (from, to) in [("  c.id = 1", "  c.id = 2"), ("this.id = 1", "this.id = 2")] {
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        let out = d.reload(&[("main.velt", &src.replacen(from, to, 1))]);
        assert_eq!(d.literals, 0, "{to}: {out:?}");
        assert!(!matches!(out, Reload::Warm), "{to}: {out:?}");
    }
    assert_eq!(taken(src, &[("this.n = 5", "this.n = 6")]), [true]);
    // Both in one save: they were the same and no longer are.
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let both = src
        .replace("this.id = 1", "this.id = 2")
        .replace("  c.id = 1", "  c.id = 3");
    let out = d.reload(&[("main.velt", &both)]);
    assert_eq!(d.literals, 0, "{out:?}");
    assert!(!matches!(out, Reload::Warm), "{out:?}");
    // What the field starts with in the class is no literal of a body.
    let init = src.replace(
        "id: number; constructor() { this.id = 1; this.n = 5; }",
        "id: number = 1;",
    );
    let mut d = Differential::start(&[("main.velt", &init)]).expect("the program builds");
    let out = d.reload(&[(
        "main.velt",
        &init.replace("id: number = 1", "id: number = 2"),
    )]);
    assert_eq!(d.literals, 0, "{out:?}");
    assert!(!matches!(out, Reload::Warm), "{out:?}");
    // Nothing goes to a task: the values are the program's alone.
    let alone = src.replace("spawn(f(c))", "f(c)");
    let edits = [("  c.id = 1", "  c.id = 2"), ("this.id = 1", "this.id = 2")];
    assert_eq!(taken(&alone, &edits), [true, true]);
}

/// A number out of the range a function of std's takes makes the call fail. A constant whose value
/// calls such a function is made once, when the program starts, and another at each use: so an edit
/// from the one to the other makes the program again, whatever makes the call one that can't be
/// repeated.
#[test]
fn an_edit_that_makes_a_constant_s_value_fail_is_no_literal_edit() {
    let src = "function text(): string { return (3.14159).toFixed(2); }
const T = text();
function main() { console.log(\"T is\", T); }
";
    let with = |n: u32| src.replace("toFixed(2)", &format!("toFixed({n})"));
    assert_eq!(taken(src, &[("toFixed(2)", "toFixed(4)")]), [true]);
    assert_eq!(taken(&with(200), &[("(200)", "(201)")]), [true]);
    let printing = src.replace("return (3", "console.log(\"made\", \"\"); return (3");
    for (old, new) in [
        (src.to_string(), with(200)),
        (with(200), src.to_string()),
        (src.to_string(), printing.clone()),
        (printing, src.to_string()),
    ] {
        let mut d = Differential::start(&[("main.velt", &old)]).expect("the program builds");
        refused(
            &[d.reload(&[("main.velt", &new)])],
            "a constant's value is made",
        );
        assert_eq!(d.literals, 0, "{new}");
    }
}

/// Any text `"cause"` tells that the program may give an error one, wherever it goes: an edit to it is
/// no edit of a literal alone, nor is one from it.
#[test]
fn a_text_that_names_a_cause_is_no_literal_edit() {
    let src = "function put(o: any, k: string): void { o[k] = 1; }
function shown(show: (s: string) => string): string { return show(\"title\"); }
function main() {
  const o: any = {};
  put(o, \"name\");
  console.log(o, shown((s) => s + \"!\"));
}
";
    for (from, to) in [
        ("o, \"name\"", "o, \"cause\""),
        ("show(\"title\")", "show(\"cause\")"),
    ] {
        let named = src.replacen(from, to, 1);
        for (old, new) in [(src, &named[..]), (&named, src)] {
            let mut d = Differential::start(&[("main.velt", old)]).expect("the program builds");
            let out = d.reload(&[("main.velt", new)]);
            assert_eq!(d.literals, 0, "{to}: {out:?}");
        }
    }
}

/// A static method is one more definition in each class that inherits it: all get the new value.
#[test]
fn a_literal_in_an_inherited_static_method_is_a_literal_edit() {
    let src = "class A {
  static kind(): string { return \"A\"; }
  static hello(): string { return \"hello \" + this.kind(); }
}
class B extends A {
  static kind(): string { return \"B\"; }
}
class C extends B {}
function main() { console.log(A.hello(), B.hello(), C.hello()); }
";
    let edits = [
        ("\"hello \"", "\"HELLO \""),
        ("\"B\"", "\"b\""),
        ("\"HELLO \"", "\"hello \""),
    ];
    assert_eq!(taken(src, &edits), vec![true; edits.len()]);
}

/// A program whose `@gpu` function calls one function by its name and one a constant holds.
const SHADED: &str = "import { gpu, gpuCode, index } from \"velt/gpu\";
const plus = (x: f32): f32 => less(x) + 1.25;
function less(x: f32): f32 { return x - 0.25; }
function twice(x: f32): f32 { return x * 1.5; }
@gpu
function shade(xs: f32[], @index i: u32): void { xs[i] = twice(plus(xs[i])) + 2.5; }
function title(): string { return \"dawn\"; }
function code(): string { return JSON.stringify(gpuCode(shade)); }
function main() { console.log(title(), 10, code()); }
";

/// `gpuCode` gives a text made of the bodies of a `@gpu` function and of those it calls: a literal
/// edited in one of these is in that text too. Each edit has the same length, so that nothing
/// after it moves.
#[test]
fn a_literal_in_a_gpu_function_is_no_literal_edit() {
    let edits = [("+ 2.5", "+ 7.5"), ("+ 7.5", "+ 2.5")];
    assert_eq!(taken(SHADED, &edits), vec![false; edits.len()]);
}

#[test]
fn a_literal_in_what_a_gpu_function_calls_is_no_literal_edit() {
    for (from, to) in [("* 1.5", "* 3.5"), ("- 0.25", "- 0.75")] {
        assert_eq!(taken(SHADED, &[(from, to), (to, from)]), [false; 2], "{to}");
    }
}

/// So is the value of a constant that such a function reads.
#[test]
fn a_constant_a_gpu_function_reads_is_no_literal_edit() {
    let src = SHADED
        .replace("@gpu\n", "const HALF: f32 = 0.5;\n@gpu\n")
        .replace("+ 2.5", "* HALF");
    let edits = [("= 0.5", "= 0.7"), ("= 0.7", "= 0.5")];
    assert_eq!(taken(&src, &edits), [false; 2]);
}

/// Nor in a function that such a one calls since an edit.
#[test]
fn a_literal_in_what_a_gpu_function_calls_by_now_is_no_literal_edit() {
    let src = SHADED.replace(
        "@gpu\n",
        "function half(x: f32): f32 { return x * 0.5; }\n@gpu\n",
    );
    let edits = [
        ("x * 0.5", "x * 0.7"),
        ("+ 2.5", "+ half(2.5)"),
        ("x * 0.7", "x * 0.2"),
        ("+ half(2.5)", "+ 2.5"),
        ("x * 0.2", "x * 0.4"),
    ];
    assert_eq!(taken(&src, &edits), [true, false, false, false, true]);
}

/// The rest of such a program is as any other: an edit there is one of literals alone, also after
/// one in the `@gpu` function.
#[test]
fn a_literal_beside_gpu_code_is_a_literal_edit() {
    let edits = [
        ("\"dawn\"", "\"dusk\""),
        ("+ 2.5", "+ 7.5"),
        ("\"dusk\"", "\"noon\""),
        ("), 10,", "), 2000,"),
    ];
    assert_eq!(taken(SHADED, &edits), [true, false, true, true]);
}

/// What is live of std goes by some texts too: a format's `%o`, the name of a member given to an `any`. A save of
/// another text asks what the code reaches only where one may be such a text (velt_sema `kept_again.rs`).
#[test]
fn a_text_that_std_is_live_for_is_found_in_an_edit() {
    let src = "const deep = { a: { b: { c: { d: 1 } } } };
const given: any = {};
function show(): void { console.log(\"it is %s\", deep); }
function give(): void { given[\"other\"] = () => \"as text\"; console.log(JSON.stringify(given)); }
show();
give();
";
    for (from, to) in [
        ("it is %s", "it is %o"),
        ("it is %s", "it is not"),
        ("\"other\"", "\"toJSON\""),
        ("as text", "as another text"),
    ] {
        let out = reloads(src, &[src.replace(from, to), src.to_string()]);
        assert_eq!(out.len(), 2, "{to}: {out:?}");
    }
}

/// The source scans keep the place of a key such as `i` in `all[i] = 1`, which another length of a text before it
/// moves: what they found isn't taken for the edited file's then (velt_sema `kept_alike.rs`).
#[test]
fn a_text_before_a_place_the_scans_keep_is_an_edit_of_its_own() {
    let src = "function fill(): number[] {
  console.log(\"fill it\");
  const all: number[] = [0, 0];
  for (let i = 0; i < 2; i++) all[i] = 1;
  return all;
}
console.log(fill().length);
";
    let to = |text: &str| src.replace("fill it", text);
    let out = reloads(src, &[to("fill in"), to("fill all of it"), src.to_string()]);
    assert_eq!(out.len(), 3);
    assert!(matches!(out[0], Reload::Warm), "nothing moves: {out:?}");
}

/// The key of a property of `globalThis` may be a constant of another module: its text names something, though
/// nothing beside it says so (velt_sema `kept_alike.rs`).
#[test]
fn a_text_that_is_a_key_of_globals_in_another_module_is_found_in_an_edit() {
    for key in [
        "Symbol.for(\"a b\")",
        "Symbol.for(`a b`)",
        "\"a b\" satisfies string",
        "\"a b\"",
        "`a b`",
    ] {
        let keys = format!("export const K = {key};\nexport const other = \"not a key\";\n");
        let main = "import { K, other } from \"./keys\";
function f(): void { (globalThis as Record<symbol | string, number | undefined>)[K] = 1; }
f();
console.log(other);
";
        let mut d = Differential::start(&[("main.velt", main), ("keys.velt", &keys)])
            .expect("the program builds");
        for (from, to) in [
            ("a b", "a b more"),
            ("not a key", "no key at all"),
            ("", ""),
        ] {
            // (Refused, or as a cold build's: this compiler compares.)
            d.reload(&[("keys.velt", &keys.replacen(from, to, 1))]);
        }
    }
}
