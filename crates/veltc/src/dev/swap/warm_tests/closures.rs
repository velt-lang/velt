//! Warm reloads of edits that add closures and move them: each keeps the number it had
//! (`velt_sema::ClosureNames`), in the warm program as in the cold one it is compared with.

use super::{Differential, Reload};

const MAIN: &str = "function make(n: number): (() => string)[] {
  return [
    () => `a ${n}`,
    () => `b ${n + 1}`,
  ];
}
function main() {
  for (const f of make(1)) { console.log(f()); }
}
";

/// The closures of `make` in the last version whose code has the text `has`, by their numbers.
fn numbered(d: &Differential, has: &str) -> Vec<String> {
    let (program, _) = d.last.as_ref().expect("a last version");
    let text = program.to_string();
    let held = (text.lines())
        .find(|l| l.starts_with("static#") && l.ends_with(has))
        .and_then(|l| l.split(' ').next());
    let Some(held) = held else { return vec![] };
    (text.split("\nfn#").skip(1))
        .filter(|code| code.split([' ', '\n', ')']).any(|w| w == held))
        .filter_map(|code| {
            let name = code.split([' ', '(']).find(|w| w.starts_with("_V"))?;
            let name = velt_vir::mangle::demangle(name);
            name.starts_with("make::{closure#").then_some(name)
        })
        .collect()
}

#[test]
fn closures_keep_their_numbers_when_others_are_added_or_moved() {
    let mut d = Differential::start(&[("main.velt", MAIN)]).expect("the program builds");
    let added = MAIN.replace("  return [\n", "  return [\n    () => `new ${n * 3}`,\n");
    // Two that capture the same and differ in more than a literal change places.
    let (a, b) = ("    () => `a ${n}`,\n", "    () => `b ${n + 1}`,\n");
    let swapped = added.replace(&format!("{a}{b}"), &format!("{b}{a}"));
    for text in [&added, &swapped] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert_eq!(numbered(&d, "\"a \""), ["make::{closure#0}"]);
        assert_eq!(numbered(&d, "\"b \""), ["make::{closure#1}"]);
        assert_eq!(numbered(&d, "\"new \""), ["make::{closure#2}"]);
    }
}

/// Two edited beside each other in their literals alone are the ones in their places.
#[test]
fn closures_whose_literals_alone_are_edited_keep_their_numbers() {
    let mut d = Differential::start(&[("main.velt", MAIN)]).expect("the program builds");
    let edited = MAIN.replace("`a $", "`c $").replace("`b $", "`d $");
    let out = d.reload(&[("main.velt", &edited)]);
    assert!(matches!(out, Reload::Warm) && d.literals == 1, "{out:?}");
    assert_eq!(numbered(&d, "\"c \""), ["make::{closure#0}"]);
    assert_eq!(numbered(&d, "\"d \""), ["make::{closure#1}"]);
}

/// An edit of literals alone keeps the last version's program with its names: not where two
/// closures that differ in a literal alone changed places, as each would run the other's code.
#[test]
fn closures_that_differ_in_a_literal_and_change_places_build_cold() {
    let main = MAIN.replace("n + 1", "n");
    let mut d = Differential::start(&[("main.velt", &main)]).expect("the program builds");
    let edited = main.replace("`a $", "`c $");
    let out = d.reload(&[("main.velt", &edited)]);
    assert!(matches!(out, Reload::Warm) && d.literals == 1, "{out:?}");
    let swapped = (edited.replace("`c $", "`x $"))
        .replace("`b $", "`c $")
        .replace("`x $", "`b $");
    match d.reload(&[("main.velt", &swapped)]) {
        Reload::Refused(why) => assert!(why.contains("changed places"), "{why}"),
        Reload::Warm => panic!("the names of the closures stayed where they were"),
    }
}

/// The views of an app with closures that come and go: what the check of an edited body leaves of one that is gone
/// is nobody's function, and says nothing of the rest of the program.
#[test]
fn a_views_handler_that_comes_or_goes_reloads_warm() {
    let app = "import { component, Card } from \"kit\";
type Model = (() => boolean) | { value: boolean };
function Press(props: { onPress: () => void; children?: string }) { props.onPress(); return <span>{props.children ?? \"\"}</span>; }
function Switch(props: { model: Model; children?: string }) { return <span>{props.children ?? \"\"}</span>; }
function Side(props: { page: number; onOpen: (n: number) => void; children?: ReturnType<typeof Card> }) { props.onOpen(props.page); return <div>{props.children ?? null}</div>; }
export const Buttons = component(({ signal }) => {
  const count = signal(1);
  return () => {
    return <div><Side page={3} onOpen={(n) => { count.value = n; }}><Switch model={() => count.value > 2}>Dark</Switch></Side><p>{count.value} clicks</p></div>;
  };
});
export const Links = component(({ signal, name }) => {
  const seen = signal(5);
  return () => <span class={name}>Links: {seen.value}</span>;
});
class Knot { n = 1; }
type Kid = boolean | string | i64 | f64 | Knot | null | undefined;
function told(f: any): boolean { const g = f as () => Kid | Kid[] | (Kid | Kid[])[]; return g() === null; }
export function last(xs: number[]): number { return told(() => \"1\") ? 0 : xs[2]; }
";
    let mut d = super::bodies::gallery(app);
    let with = app.replacen(
        "<p>{count",
        "<Press onPress={() => { count.value += 1; }}>Turn</Press><p>{count",
        1,
    );
    let first = app.replacen(
        "<div><Side",
        "<div><Press onPress={() => { count.value += 1; }}>Turn</Press><Side",
        1,
    );
    for (i, text) in [with.as_str(), first.as_str(), app].iter().enumerate() {
        let out = d.reload(&[("buttons.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {text}");
        // (The first one's `Press` makes types the program had not.)
        assert!(i == 0 || d.whole.is_none(), "{i}: {:?}", d.whole);
    }
}

/// A function literal that comes and goes again and again: in a component of a constant, in a method of a class, one
/// that changes what it captures. Nothing else of the program is lowered again, also where it takes functions out of
/// an `any`, whose own literals are gone with each check, and the functions the passes make get other numbers.
#[test]
fn a_literal_that_comes_and_goes_leaves_the_rest_as_it_was() {
    let held = "export class Knot { n = 1; toString(radix?: number): string { return `k${radix ?? this.n}`; } }
type Kid = boolean | string | i64 | f64 | Knot | null | undefined;
export function told(f: any): boolean { const g = f as () => Kid | Kid[] | (Kid | Kid[])[]; return g() === null; }
";
    let app = "import { component } from \"kit\";
import { Knot, told } from \"./held\";
function Press(props: { onPress: () => void; children?: string }) { props.onPress(); return <span>{props.children ?? \"\"}</span>; }
export const Buttons = component(({ signal }) => {
  const count = signal(1);
  return () => { return <div><Press onPress={() => { count.value = 2; }}>Two</Press><p>{count.value} clicks</p></div>; };
});
export const Links = component(({ signal, name }) => {
  const seen = signal(5);
  return () => <span class={name}>Links: {seen.value}</span>;
});
class Steps {
  all: (() => number)[] = [];
  fill(n: number): number { this.all.push(() => n); return this.all.length; }
}
export function last(xs: number[]): number {
  let most = 0;
  const l = [new Knot()];
  const text = `${l}`;
  xs.forEach((x) => { most += x; });
  return told(() => \"1\") ? 0 : most + text.length + new Steps().fill(2);
}
";
    let edits = [
        (
            "<p>{count",
            "<Press onPress={() => { count.value += 1; }}>Turn</Press><p>{count",
        ),
        (
            "this.all.push(() => n);",
            "this.all.push(() => n); this.all.push(() => n * 2);",
        ),
        (
            "most += x; });",
            "most += x; }); xs.forEach((x) => { most -= x / 2; });",
        ),
    ];
    let mut d = super::bodies::gallery_with(app, &[("held.velt", held)]);
    for (from, to) in edits {
        assert!(app.contains(from), "{from}");
        let with = app.replacen(from, to, 1);
        for round in 0..5 {
            for text in [with.as_str(), app] {
                let out = d.reload(&[("buttons.velt", text)]);
                assert!(matches!(out, Reload::Warm), "{out:?}: {to}, {round}");
                assert_eq!(d.whole, None, "{to}, {round}, with: {}", text == with);
            }
        }
    }
}

/// All literals of a function taken out and put back, twice: each time they are others than those before, as values
/// of those may be kept, in the warm program as in the cold one.
#[test]
fn literals_put_back_have_numbers_no_version_had() {
    let within = MAIN.replace(
        "function main",
        "function plain(): string { return \"p\"; }\nfunction main",
    );
    let within = within.replace("make(1))", "[...make(1), plain])");
    let out = within
        .replace("() => `a ${n}`", "plain")
        .replace("() => `b ${n + 1}`", "plain");
    let mut d = Differential::start(&[("main.velt", &within)]).expect("the program builds");
    assert_eq!(numbered(&d, "\"a \""), ["make::{closure#0}"]);
    for a in [2, 4] {
        for text in [&out, &within] {
            let took = d.reload(&[("main.velt", text)]);
            assert!(matches!(took, Reload::Warm), "{took:?}");
        }
        // (The code of those before may be there yet, for their values.)
        let all = numbered(&d, "\"a \"");
        let new = format!("make::{{closure#{a}}}");
        assert!(all.contains(&new), "{all:?}: {new}");
    }
}

/// A function literal that takes one more capture or parameter, given to a function of another file whose
/// caller keeps a part of what the literal gets: a reload goes warm with the cold program or refuses.
#[test]
fn a_closure_that_takes_more_is_right_or_refused() {
    let lib = "export class Cell { s: string; constructor(s: string) { this.s = s; } }
export class Holder { c: Cell = new Cell(\"a\"); }
export function give(h: Holder, f: (h: Holder, n: number) => void): string {
  const c = h.c;
  f(h, 2);
  return c.s;
}
";
    let main = "import { Holder, Cell, give } from \"./lib\";
function run(n: number): string {
  const h = new Holder();
  const kept = h.c;
  const most = [n].map((x) => x + 1);
  const got = give(h, (h) => { console.log(h.c.s); });
  return got + kept.s + most.length;
}
function main() { console.log(run(1)); }
";
    let mut d = Differential::start(&[("main.velt", main), ("lib.velt", lib)]).expect("builds");
    let mut now = main.to_string();
    let edits = [
        ("console.log(h.c.s);", "h.c = new Cell(`b${n}`);"),
        ("(h) => { h.c", "(h, k) => { most.push(k); h.c"),
        ("(x) => x + 1", "(x, i) => x + i + n"),
        ("  const got", "  const more = [1, 2].map((x) => x + n + most.length);\n  most.push(more[0]);\n  const got"),
    ];
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        // (The reload compares a warm program with the cold one itself.)
        if let Reload::Refused(why) = d.reload(&[("main.velt", &now)]) {
            eprintln!("{from}: {why}");
        }
    }
}

/// The `<toString>` of a class whose own takes a parameter is made by the passes after the bodies' check,
/// so its number is another's once a closure is added, which lowered code calls it by: it has it back.
#[test]
fn a_function_whose_number_a_closure_takes_has_it_back() {
    let main = "class P { toString(radix?: number): string { return `p${radix ?? 0}`; } }
function text(p: P): string { const l: P[] = [p]; return `${l}` + l.join(); }
function apply(f: (x: number) => number, x: number): number { return f(x); }
function run(xs: number[]): number {
  const one = apply((x) => x + xs.length, xs.length) + apply((x) => x - xs.length, 1);
  return one;
}
function main() { console.log(text(new P()), run([1])); }
";
    let mut d = Differential::start(&[("main.velt", main)]).expect("builds");
    let added = main.replace(
        "  return one;",
        "  const two = apply((x) => x * 2 + xs.length, one);\n  return two;",
    );
    let out = d.reload(&[("main.velt", &added)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert_eq!(d.whole, None);
}

/// Two classes of one name, in two functions or two files, of which the second alone is lowered: the
/// first one's `<toString>` takes the second's number when a closure is added, and has another name.
#[test]
fn classes_of_one_name_are_told_apart_when_their_numbers_move() {
    let class = |text: &str| {
        format!(
            "class P {{ toString(radix?: number): string {{ return `{text}${{radix ?? 0}}`; }} }}"
        )
    };
    let first = "const p = new P(); return p.toString(2).length;";
    let second = "const l: P[] = [new P()]; return `${l}` + l.join();";
    let rest = "function apply(f: (x: number) => number, x: number): number { return f(x); }
function run(xs: number[]): number {
  const one = apply((x) => x + xs.length, xs.length) + apply((x) => x - xs.length, 1);
  return one;
}
function main() { console.log(first(), second(), run([1])); }
";
    let (a, b) = (class("a"), class("b"));
    let nested = format!(
        "function first(): number {{ {a} {first} }}\nfunction second(): string {{ {b} {second} }}\n{rest}"
    );
    let main =
        format!("import {{ first }} from \"./a\";\nimport {{ second }} from \"./b\";\n{rest}");
    let a = format!("{a}\nexport function first(): number {{ {first} }}\n");
    let b = format!("{b}\nexport function second(): string {{ {second} }}\n");
    for files in [
        vec![("main.velt", nested.as_str())],
        vec![("main.velt", main.as_str()), ("a.velt", &a), ("b.velt", &b)],
    ] {
        let mut d = Differential::start(&files).expect("builds");
        let added = files[0].1.replace(
            "  return one;",
            "  const two = apply((x) => x * 2 + xs.length, one);\n  return two;",
        );
        let out = d.reload(&[("main.velt", &added)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert_eq!(d.whole, None);
    }
}

/// A closure that captures a variable more or less is a new one from then on, and those made before keep
/// their code: each version is the cold one's, however often the edit is taken back.
#[test]
fn a_closure_that_captures_something_else_has_another_number() {
    let main = "class Signal { constructor(public value: number) {} }
type Setup = (ends: (() => void)[]) => () => string;
class Component { constructor(readonly setup: Setup) {} }
function component(setup: Setup): Component { return new Component(setup); }
const Page = component((ends) => {
  const saving = new Signal(0);
  const presses = new Signal(0);
  let timer: number | null = null;
  const save = () => {
    saving.value = 1;
    timer = saving.value;
  };
  ends.push(() => {
    if (timer !== null) { console.log(\"end\"); }
  });
  return () => [1, 2].map((n) => `${n} ${presses.value}`).join() + apply(save);
});
function apply(f: () => void): string { f(); return \"\"; }
function main() {
  const ends: (() => void)[] = [];
  const show = Page.setup(ends);
  console.log(show());
  for (const end of ends) end();
}
";
    let edits = [
        ("timer !== null)", "timer !== null && presses.value > 1)"),
        (
            "saving.value = 1;",
            "saving.value = 1; console.log(`${presses.value}`);",
        ),
        ("+ apply(save)", "+ apply(() => save())"),
        // Its variable becomes one that two closures change.
        ("console.log(\"end\");", "timer = 3;"),
    ];
    let mut d = Differential::start(&[("main.velt", main)]).expect("builds");
    for (from, to) in edits {
        assert_eq!(main.matches(from).count(), 1, "{from}");
        let edited = main.replacen(from, to, 1);
        for text in [edited.as_str(), main, edited.as_str(), main] {
            let out = d.reload(&[("main.velt", text)]);
            assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        }
    }
}

/// The same where the cycle collector looks through function values: the environment that holds the edited
/// closure is looked into by glue that names the closures of its type.
#[test]
fn a_closure_that_captures_something_else_is_looked_into() {
    let main = "class Button { onPress: () => void = () => {}; next: Button | null = null; }
class Page { buttons: Button[] = []; presses = 0; saving = false; }
function build(): Page {
  const page = new Page();
  const one = new Button();
  let timer: number | null = null;
  const save = () => {
    page.saving = true;
  };
  const end = () => {
    if (timer !== null) page.presses = 0;
  };
  one.onPress = () => { save(); page.presses += 1; };
  const two = new Button();
  two.onPress = () => { save(); end(); one.onPress(); timer = page.presses; };
  one.next = two;
  two.next = one;
  page.buttons.push(one, two);
  return page;
}
function main() {
  for (let i = 0; i < 3; i++) {
    const page = build();
    for (const b of page.buttons) b.onPress();
    console.log(page.presses, page.saving);
  }
}
";
    let edits = [
        (
            "if (timer !== null) page",
            "if (timer !== null && one.next === null) page",
        ),
        ("page.saving = true;", "page.saving = timer === null;"),
        ("save(); page.presses += 1;", "page.presses += 1;"),
    ];
    let mut d = Differential::start(&[("main.velt", main)]).expect("builds");
    for (from, to) in edits {
        assert_eq!(main.matches(from).count(), 1, "{from}");
        let edited = main.replacen(from, to, 1);
        for text in [edited.as_str(), main, edited.as_str(), main] {
            let out = d.reload(&[("main.velt", text)]);
            assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
            // Only what reads the closure is lowered again.
            assert_eq!(d.whole, None, "{to}");
        }
    }
}

/// A function literal in another one goes, which the check of what runs beside a borrow had changed: its body as
/// that left it isn't put back.
#[test]
fn a_literal_in_another_goes_that_a_check_had_changed() {
    let src = "class Bus {
  subs: (() => void)[] = [];
  add(f: () => void): void { this.subs.push(f); }
}
function boom(n: number): void { if (n > 3) throw new Error(\"boom\"); }
function bang(n: number): void { if (n > 4) throw new Error(\"bang\"); }
function calm(n: number): number { return n * 2; }
function build(bus: Bus): number {
  let n = 0;
  bus.add(() => { n += calm(n); const near = (a: number): number => a + n; n = near(n); });
  const own = (k: number): number => { const late = () => { bang(n); }; bus.add(late); late(); return k + 1; };
  return own(n);
}
function main() {}
";
    let edited = src
        .replace(
            "const near = (a: number): number => a + n; n = near(n);",
            "n = calm(n);",
        )
        .replace(
            "const late = () => { bang(n); }; bus.add(late); late();",
            "try { boom(n); } catch { n = 1; }",
        );
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    // (They may be built cold, for what the program's types say; `Differential` fails where the check does.)
    for text in [edited.as_str(), src] {
        d.reload(&[("main.velt", text)]);
    }
}

/// Two closures of one function, of different types, that the collector may come through: the first is taken out,
/// and the second is at its place then. What was known of the first by its number says nothing of the second, in
/// this version and in those after it, with the first back.
#[test]
fn a_closure_at_the_place_of_one_taken_out_is_known_as_itself() {
    let program = |first: &str, second: &str| {
        format!(
            "class Node {{
  next: Node | null = null;
  count: (() => number) | null = null;
  name: ((s: string) => string) | null = null;
}}
function ring(n: number): Node {{
  const a = new Node();
  const text = `t${{n}}`;
  a.next = a;
  {first}
  {second}
  return a;
}}
function main() {{
  const all = [ring(1), ring(2)];
  console.log(all.map((a) => `${{a.count?.() ?? 0}} ${{a.name?.(\"x\") ?? \"none\"}} ${{a.next === a}}`).join());
}}
"
        )
    };
    let first = "a.count = () => (a.next === a ? n : 0);";
    let second = "a.name = (s) => s + text;";
    let holds = "a.name = (s) => s + text + (a.next === a);";
    let mut d =
        Differential::start(&[("main.velt", &program(first, second))]).expect("the program builds");
    for (first, second) in [
        ("", second),
        ("", holds),
        (first, holds),
        ("", second),
        (first, ""),
        (first, second),
    ] {
        let out = d.reload(&[("main.velt", &program(first, second))]);
        assert!(matches!(out, Reload::Warm), "{first} {second}: {out:?}");
    }
}
