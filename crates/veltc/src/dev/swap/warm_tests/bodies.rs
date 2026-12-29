//! Edits of the bodies a save may change (`velt_syntax::bodies`), wherever they are in their file
//! and whatever their length: function literals in initializers, bodies that grow and shrink, files
//! the source rewrites change.

use super::*;

/// An edit that changes a body's length takes it from the body's room: what follows in the file
/// keeps its code, with the lines and columns it has now (in panics' texts and line tables,
/// compared with the cold build's), whether the lines after it move or, on its own line, only
/// columns. Longer and shorter, one after the other.
#[test]
fn a_length_changing_edit_reloads_warm() {
    let src = "function a(): string {
  return \"x\";
}
function b(xs: number[]): number {
  if (xs.length > 10) throw new Error(\"big\");
  return xs[3] * 2;
}
function main() {
  console.log(a());
  try { console.log(b([1, 2, 3, 4])); } catch (e) { console.log(String(e)); }
}
";
    let longer = src.replace("return \"x\";", "// A line more.\n\n  return \"longer\";");
    let shorter = src.replace("\n  return \"x\";\n", "return \"\";");
    let as_written = |before: &str, edits: &[String], spliced: bool| {
        let mut d = Differential::start(&[("main.velt", before)]).expect("the program builds");
        d.roomless = true;
        for e in edits {
            let out = d.reload(&[("main.velt", e)]);
            assert!(matches!(out, Reload::Warm), "{out:?}");
            assert!(!spliced || d.whole.is_none(), "{:?}", d.whole);
        }
    };
    as_written(
        src,
        &[longer.clone(), shorter, longer, src.to_string()],
        true,
    );
    let one_line = "const handlers: Array<(n: number) => number> = [];
function register(): void { handlers.push((n) => n + 1); } function f(xs: number[]): number { return xs[0]; }
function main() { register(); console.log(handlers[0](1), f([1])); }
";
    let edited = one_line.replace(
        "handlers.push((n) => n + 1);",
        "let k = 5; handlers.push((n) => n + k); k = 6;",
    );
    // A variable more that the function literal captures: lowered whole.
    as_written(one_line, &[edited, one_line.to_string()], false);
    let edited = one_line.replace("n + 1", "n + 1000");
    as_written(one_line, &[edited, one_line.to_string()], true);
}

/// The files kept between saves hold their text as it was written, not the blanks, also those an edit
/// is compared with: it reloads all the same, with the places and the warnings of the cold build after
/// it in its file and in others (compared by the harness).
#[test]
fn an_edit_reloads_from_files_whose_room_was_never_made() {
    let main = "import { size, twice } from \"./app\";
function main() {
  console.log(size([1, 2]), twice(4));
}
";
    let app = "export function size(xs: number[]): number {
  return xs.length;
}
export function twice(n: number): number {
  const xs = [n];
  [0, 0].forEach((x) => { n += x; });
  if (n > 100) throw new Error(\"big\");
  return n * 2 + size(xs);
}
";
    let mut d = Differential::start(&[("main.velt", main), ("app.velt", app)]).expect("builds");
    let own = |d: &Differential| -> Vec<bool> {
        (d.cold_files.files())
            .filter(|(_, f)| !f.room().is_empty())
            .map(|(_, f)| f.has_room_made())
            .collect()
    };
    assert_eq!(own(&d), [false, false], "both files have room, unmade");
    let edited = app.replace("return xs.length;", "// é\n  return xs.length + 1;");
    let out = d.reload(&[("app.velt", &edited)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert_eq!(
        own(&d).iter().filter(|made| **made).count(),
        1,
        "the edited one's"
    );
    let out = d.reload(&[("app.velt", app)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
}

/// A body that outgrows the room it has moves what follows it: refused, and the cold build that
/// follows makes new room.
#[test]
fn an_edit_that_outgrows_its_room_refuses() {
    let src = "function a(): number {
  return 1;
}
function main() { console.log(a()); }
";
    let grown = src.replace(
        "return 1;",
        &format!("/* {} */\n  return 2;", "x".repeat(5000)),
    );
    let more = grown.replace("return 2;", "const n = 2;\n  return n + 1;");
    let out = reloads(src, &[grown, more]);
    refused(&out, "moves");
    assert!(matches!(out[1], Reload::Warm), "{out:?}");
}

/// An edit in a function literal of a variable's or static field's initializer checks that
/// initializer again: a render function or a handler kept at module level, in the edited file
/// or used from another.
#[test]
fn an_edit_in_an_initializers_function_literal_reloads_warm() {
    let main = "import { App, on, T, add } from \"./app\";
function main() {
  console.log(App.draw(2), on.a(1), on.b(2), T.make(3), add(1, 2));
}
";
    let app = "export class View {
  f: (n: number) => string;
  constructor(f: (n: number) => string) { this.f = f; }
  draw(n: number): string { return this.f(n); }
}
export function view(f: (n: number) => string): View { return new View(f); }
export const App = view((n) => {
  const twice = [n].map((x) => x * 2);
  return `<p>${twice[0]}</p>`;
});
export const on = { a: (n: number) => n + 1, b: (n: number) => { return n + 2; } };
export class T { static make = (n: number): number => { return n * 3; }; }
export const add = (a: number, b: number): number => a + b;
export function last(xs: number[]): number { return xs[7]; }
";
    let edits = [
        (
            "  return `<p>",
            "  const more = [1, 2].map((x) => x + n);\n  return `<b>${more[1]}</b><p>",
        ),
        // `main`'s code has the values of `on` and `add`, and with them their lines and columns.
        (
            "return this.f(n);",
            "\n    // a line\n    return this.f(n);",
        ),
        ("n + 1,", "(n + 10) * 2,"),
        ("return n + 2;", "const k = 4; return n + k;"),
        ("return n * 3;", "return n * 30;"),
        ("=> a + b;", "=> a - b - 1;"),
    ];
    let mut d = Differential::start(&[("main.velt", main), ("app.velt", app)]).expect("builds");
    let mut now = app.to_string();
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("app.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
        // (One more function passed to `map` is one more instance of it: lowered whole.)
        let whole = d.whole.clone().unwrap_or_default();
        match to.contains("map") {
            true => assert!(
                whole.contains("tells lowering something new"),
                "{from}: {whole}"
            ),
            false => assert_eq!(whole, "", "{from}: lowered whole"),
        }
    }
    assert!(matches!(d.reload(&[("app.velt", app)]), Reload::Warm));
}

/// A program drawn by a JSX runtime in a package beside it: `app` is its `buttons.velt`, which has
/// the views `Buttons` and `Links` and a function `last`.
pub(super) fn gallery(app: &str) -> Differential {
    gallery_with(app, &[])
}

/// [`gallery`] with the files `more` beside the app's.
pub(super) fn gallery_with(app: &str, more: &[(&str, &str)]) -> Differential {
    let runtime = |name: &str| golden(&format!("_jsx_test_provider/{name}"));
    let (jsx, render, types) = (runtime("jsx-runtime"), runtime("render"), runtime("types"));
    let kit = "import { Element } from \"./render\";
import { jsx } from \"./jsx-runtime\";
export { render } from \"./render\";
export class Signal {
  value: number;
  constructor(value: number) { this.value = value; }
}
export type Setup = { signal: (value: number) => Signal; name: string };
export function component(setup: (ctx: Setup) => () => Element): () => Element {
  return setup({ signal: (value) => new Signal(value), name: \"view\" });
}
export function Card(props: { title: string }): Element {
  return jsx(\"b\", [], [], [props.title], null);
}
";
    let main = "import { render } from \"kit\";
import { Buttons, Links, last } from \"./buttons\";
async function main() {
  console.log(await render(Buttons()), await render(Links()), last([1, 2, 3]));
}
";
    let mut files = vec![
        ("main.velt", main),
        ("buttons.velt", app),
        (
            "package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"gallery\",
  version: \"0.1.0\",
  dependencies: { kit: { path: \"_kit\" } },
  jsx: { importSource: \"kit\" },
};
",
        ),
        (
            "_kit/package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"kit\", version: \"0.1.0\" };
",
        ),
        ("_kit/src/lib.velt", kit),
        ("_kit/src/jsx-runtime.velt", &jsx),
        ("_kit/src/render.velt", &render),
        ("_kit/src/types.velt", &types),
    ];
    files.extend(more);
    Differential::start(&files).expect("the program builds")
}

/// The views of an app as a UI library has them written: exported variables holding what the
/// library's `component` makes of a setup arrow, whose parameter is destructured, which keeps
/// state and returns the arrow that renders, with a component of the package in its JSX. An
/// edited text, of the same length or another, in one of several of a file.
#[test]
fn an_edited_text_in_a_views_jsx_reloads_warm() {
    let app = "import { component, Card } from \"kit\";
export const Buttons = component(({ signal }) => {
  const count = signal(1);
  const add = () => { count.value += 1; };
  return () => {
    add();
    return <div><h1>Buttons</h1><Card title=\"Primary\" /><p>{count.value} clicks</p></div>;
  };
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
        (">Buttons<", ">Bottoms<"),
        (">Bottoms<", ">All of the buttons<"),
        ("\"Primary\"", "\"One\""),
        (" clicks</p>", " clicks</p>\n      <br />"),
        (">Links: ", ">Where to go: "),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("buttons.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
        assert_eq!(d.whole, None, "{from}: lowered whole");
    }
}

/// A module the source rewrites change (a generic arrow made a function, a parameter that is
/// assigned): the edited code is checked as they leave it, here and in the functions beside it.
#[test]
fn an_edit_in_a_module_the_rewrites_change_reloads_warm() {
    let src = "const id = <T>(x: T): T => x;
function count(n: number): number {
  n = n + 1;
  const twice = () => { n = n * 2; };
  twice();
  return n;
}
function other(xs: number[]): number { return xs[1]; }
function main() { console.log(id(\"a\"), count(1), other([1, 2])); }
";
    let out = edit(src, "return n;", "const more = 3;\n  return n + more;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    let out = edit(src, "return xs[1];", "return xs[0] + xs[1];");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// Which array literals hold any value is told by a whole module's code: an edit that first
/// writes another function's array through `any` changes how that function is checked.
#[test]
fn an_edit_writing_anothers_array_through_any_refuses() {
    let src = "function make(): any {
  const d: any = [1, 2];
  return d;
}
function main() {
  const d: any = make();
  console.log(d.length);
}
";
    let out = edit(
        src,
        "console.log(d.length);",
        "d[0] = \"s\"; console.log(d.length);",
    );
    refused(&out, "array literals");
}

/// What other code sees of a variable that holds a function literal: the type of what it gives,
/// and what it throws. An edit that changes either refuses.
#[test]
fn an_edit_changing_what_a_function_literal_gives_or_throws_refuses() {
    let src = "const f = (n: number) => { return n; };
const g = (n: number) => { return n; };
function main() {
  console.log(f(1));
  try { console.log(g(1)); } catch (e) { console.log(\"caught\"); }
}
";
    let given = src.replacen("return n;", "return \"n\" + n;", 1);
    refused(&reloads(src, &[given]), "sees of");
    let thrown = src.replacen(
        "g = (n: number) => { return n; }",
        "g = (n: number) => { if (n > 0) throw new Error(\"x\"); return n; }",
        1,
    );
    // The type of `g` is the same: any function may throw. The program had no error before.
    refused(&reloads(src, std::slice::from_ref(&thrown)), "std");
    // Where it had one, the reload is the program a cold build makes.
    let h = "function h(n: number): number { if (n > 5) throw new Error(\"h\"); return n; }
console.log(h(1));
";
    let out = reloads(&format!("{src}{h}"), &[format!("{thrown}{h}")]);
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
}

/// Expressions as bodies, whose end is their declaration's: without a semicolon, in a static field
/// whose type the parser takes from its initializer, one arrow giving another. After an edit
/// that moved lines, and then once more.
#[test]
fn an_arrow_that_ends_its_declaration_reloads_warm() {
    let src = "const add = (a: number) => a + 1
const curried = (a: number) => (b: number) => a + b
class T {
  static readonly label = (n: number) => `n${n}`;
  static twice = (n: number) => n * 2
  static of = [(n: number) => n + 3]
}
function first(): string {
  return \"x\";
}
function main() {
  console.log(first(), add(1), curried(1)(2), T.label(3), T.twice(4), T.of[0](5));
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let mut now = src.to_string();
    for (from, to) in [
        ("return \"x\";", "// a line\n\n  return \"longer\";"),
        ("`n${n}`", "`number ${n}`"),
        ("a + 1", "a + 1 + 100"),
        ("=> a + b", "=> a * b + 10"),
        ("n * 2", "n"),
        ("n + 3", "n + 30"),
        ("`number ${n}`", "`${n}`"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
    }
}

/// A type declared in an edited body is the first check's definition: an edit that leaves it as and
/// where it was reloads warm, one of its own code or place refuses.
#[test]
fn an_edit_of_a_type_declared_in_a_body_refuses() {
    let src = "function f(): number {
  class Local { n = 1; }
  return new Local().n;
}
const g = () => { class Inner { n = 5; } return new Inner().n; };
function main() { console.log(f(), g()); }
";
    let out = edit(src, "return new Local().n;", "return new Local().n + 2;");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    refused(&edit(src, "n = 1;", "n = 7;"), "a declaration in the body");
    refused(&edit(src, "n = 5;", "n = 7;"), "a declaration in the body");
}

/// So is a function declared in an edited body: one left as and where it was reloads warm, an edit
/// in it, or one that moves it, refuses.
#[test]
fn an_edit_of_a_function_declared_in_a_body_refuses() {
    let src = "function f(): number {
  const by = 1;
  function add(n: number): number { return n + 1; }
  return add(by) * 2;
}
function main() { console.log(f()); }
";
    let out = edit(src, "add(by) * 2", "add(by) * 2 + 3");
    assert!(matches!(out[0], Reload::Warm), "{out:?}");
    refused(&edit(src, "n + 1;", "n + 7;"), "a declaration in the body");
    refused(
        &edit(src, "by = 1;", "by = 100;"),
        "a declaration in the body",
    );
}

/// What the first check kept by an expression's place is not read for what is there now: a call
/// that gives its argument back gives literals that widen, or, of a variable of a literal type,
/// that don't.
#[test]
fn an_edit_putting_another_call_in_the_place_of_one_refuses() {
    let src = "function id<T>(x: T): T { return x; }
const list = [1, 2];
const W = list.length > 1 ? \"x\" : \"y\";
const N: \"x\" | \"y\" = \"y\";
function f(): string {
  let v = id(W);
  v = \"other\";
  return v;
}
function main() { console.log(f(), W, N); }
";
    refused(&edit(src, "id(W)", "id(N)"), "it reports something");
}

/// A package the app uses by path, outside the app's directory (a UI library worked on with the
/// app that shows it): an edit of its bodies reloads warm as one of the app's does.
#[test]
fn an_edit_in_a_package_used_by_path_reloads_warm() {
    let lib = "export { label } from \"./label\";
export function twice(n: number): number {
  return n * 2;
}
export const card = (title: string) => `<b>${title}</b>`;
export function last(xs: number[]): number { return xs[3]; }
";
    let label = "export function label(n: number): string { return `n${n}`; }\n";
    let files = [
        (
            "app/main.velt",
            "import { twice, card, last, label } from \"kit\";
function main() { console.log(twice(4), card(\"a\"), last([1, 2, 3, 4]), label(5)); }
",
        ),
        (
            "app/package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"app\",
  version: \"0.1.0\",
  dependencies: { kit: { path: \"../kit\" } },
};
",
        ),
        (
            "kit/package.velt",
            "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"kit\", version: \"0.1.0\" };
",
        ),
        ("kit/src/lib.velt", lib),
        ("kit/src/label.velt", label),
    ];
    let mut d = Differential::start_at(&files, "app/main.velt").expect("the program builds");
    let mut now = lib.to_string();
    for (from, to) in [
        ("return n * 2;", "const more = 1;\n  return n * 2 + more;"),
        ("<b>${title}</b>", "<strong>${title}</strong>"),
        ("return xs[3];", "return xs[0] + xs[3];"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("kit/src/lib.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
        assert_eq!(d.whole, None, "{from}: lowered whole");
    }
    let out = d.reload(&[(
        "kit/src/label.velt",
        &label.replace("`n${n}`", "`no. ${n}`"),
    )]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
}

/// Where unsafe code may be, and its `// SAFETY:` comments, are checked on a reload too: an edit
/// that breaks a rule is the cold front end's to report, in the program and in a package it uses
/// by path; one that keeps the rules reloads warm.
#[test]
fn an_edit_that_breaks_a_rule_of_unsafe_code_refuses() {
    let main = "import { one } from \"kit\";
function two(): number { return 2; }
function main() { console.log(one(), two()); }
";
    let kit = "export function one(): number {
  // SAFETY: nothing here needs any.
  return unsafe { 1 };
}
";
    let app = "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"app\",
  version: \"0.1.0\",
  dependencies: { kit: { path: \"../kit\" } },
  allowNative: [\"kit\"],
};
";
    let native = "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"kit\", version: \"0.1.0\", native: { c: {} } };
";
    let start = || {
        let files = [
            ("app/main.velt", main),
            ("app/package.velt", app),
            ("kit/package.velt", native),
            ("kit/src/lib.velt", kit),
        ];
        Differential::start_at(&files, "app/main.velt").expect("the program builds")
    };
    let mut d = start();
    let kept = kit.replace("{ 1 }", "{ 10 }");
    let out = d.reload(&[("kit/src/lib.velt", &kept)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let bare = kit.replace("SAFETY: nothing", "Nothing");
    refused(&[d.reload(&[("kit/src/lib.velt", &bare)])], "unsafe code");
    let raw = main.replace("return 2;", "return unsafe { 3 };");
    refused(&[start().reload(&[("app/main.velt", &raw)])], "unsafe code");
}

/// A constant that is an object or a call is made by a function of its own: an edit of its
/// initializer, whatever its length, changes that function and no user of the constant, in its file
/// or another, `main` included.
#[test]
fn an_edited_constant_reloads_warm() {
    let lib = "type Color = { r: number; g: number };
export type Style = { gap: number; color: Color; name: string };
function rgb(n: number): Color { return { r: Math.floor(n / 256), g: n % 256 }; }
export const RED = rgb(0xaa00);
export const CARD: Style = { gap: 5, color: RED, name: \"card\" };
export const BIG: Style = { ...CARD, gap: 9 };
export const list = Object.freeze({ n: [1, 2].map((x) => x * CARD.gap) });
export class Theme { static readonly dark: Style = { gap: 1, color: RED, name: \"dark\" }; }
";
    let main = "import { BIG, CARD, list, RED, Theme } from \"./lib\";
import { width } from \"./other\";
function main() {
  console.log(RED.r, CARD.gap, CARD.color.g, BIG.gap, BIG.name, list.n[1], Theme.dark.gap, width());
}
";
    let other = "import { CARD } from \"./lib\";
export function width(): number { return CARD.gap * 2; }
";
    let files = [
        ("main.velt", main),
        ("lib.velt", lib),
        ("other.velt", other),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let mut now = lib.to_string();
    for (from, to) in [
        ("rgb(0xaa00)", "rgb(0x1)"),
        ("gap: 5, color: RED", "gap: 1005, color: RED"),
        (
            "{ ...CARD, gap: 9 }",
            "{ ...CARD, gap: 9, name: \"big one\" }",
        ),
        ("x * CARD.gap", "x * CARD.gap + CARD.color.r"),
        ("{ gap: 1, color: RED", "{ gap: 2, color: RED"),
        ("rgb(0x1)", "rgb(0xbeef)"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("lib.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(d.whole, None, "{to}: only what changed is lowered again");
    }
    // Another type is what others see of it.
    let other_type = now.replacen(
        "export const RED = rgb(0xbeef)",
        "export const RED = { r: 4 }",
        1,
    );
    let out = d.reload(&[("lib.velt", &other_type)]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
}

/// What a call's function is known to be is asked of the edited program: a call that now names
/// another closure, one that writes the field a local was read from, at the place of the old one.
#[test]
fn a_call_that_names_another_closure_is_known_as_that_one() {
    let src = "class Box { s: string = \"a\"; n: number = 0; }
function go(b: Box): string {
  const quiet = (n: number): void => { b.n += n; };
  const noisy = (n: number): void => { b.s = `z${n}`; };
  const s = b.s;
  quiet(1);
  noisy(2);
  return s + b.s;
}
function main() {
  const b = new Box();
  console.log(go(b), go(b), b.n);
}
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let swapped = src.replace("quiet(1);\n  noisy(2);", "noisy(1);\n  quiet(2);");
    let once = src.replace("quiet(1);\n  noisy(2);", "quiet(1);\n  quiet(2);");
    for text in [&once, &swapped, &src.to_string(), &swapped] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
    }
}

/// An edited body that calls functions nothing called before: they get numbers of their own, and
/// not those of the functions the optimizer added after the lowering's (the allocator's wrappers),
/// which the kept functions call by number.
#[test]
fn a_function_first_called_by_an_edit_gets_a_number_of_its_own() {
    let main = "function id<T>(x: T): T { return x; }
function yes(): boolean { return true; }
function a(): { n: number; s: string; b: boolean } { return { n: id(1), s: \"a\", b: true }; }
function main() { const l = a(); console.log(l.n, l.s, l.b); }
";
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    let mut now = main.to_string();
    for (from, to) in [
        ("s: \"a\"", "s: id(\"b\")"),
        ("b: true", "b: yes()"),
        ("b: yes()", "b: false"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(d.whole, None, "{to}: only what changed is lowered again");
    }
}

/// The same where what the edit first needs is std's: a field's text, then a text given as an `any`.
/// The program's arrays grow, so a kept function calls the allocator's second wrapper, too.
#[test]
fn std_code_an_edit_first_needs_gets_numbers_of_its_own() {
    let main = "class C { a: number = 2; b: number = 3; at(x: any): any { return x; } }
function cls(n: number): string { const c = new C(); return c.a + \":\" + c.b + c.at(1); }
function grown(): string { const l: number[] = []; for (let i = 0; i < 9; i++) l.push(i); return l.join(); }
function main() {
  console.log(cls(1), grown(), [1, 2].map((x) => x * 2).join());
}
";
    let edits = [
        (
            "return c.a + \":\" + c.b + c.at(1);",
            "return String(c.b * 10) + c.at(\"s\");",
        ),
        ("c.b * 10", "c.b * 100"),
    ];
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    let mut now = main.to_string();
    for (from, to) in edits {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(d.whole, None, "{to}: only what changed is lowered again");
    }
}

/// What a round before the last decided of an expression (a variable with room for what its literal
/// spreads) holds for that expression alone: an edit of it is checked cold.
#[test]
fn an_edit_of_what_an_earlier_round_decided_of_is_checked_cold() {
    let main = "function main(): void {
  type A = { a: number };
  const n = { b: 3 };
  const passed: A = { a: 2, ...n };
  console.log(passed);
  const all: A[] = [];
  const pushed: A = { a: 3, ...n };
  all.push(pushed);
  console.log(all.length, all[0].a);
}
";
    refused(&edit(main, "a: 3", "a: 37"), "an earlier round");
    let out = edit(main, "all.length, ", "");
    assert!(out.iter().all(|r| matches!(r, Reload::Warm)), "{out:?}");
}

/// A constant that is a literal, a text or a list, or computed of these, is written into the code
/// that uses it: an edit of it checks and lowers that code again, in every file, and nothing else.
#[test]
fn an_edited_literal_reloads_warm_with_the_code_that_uses_it() {
    let lib = "export const GAP = 18;
export const RATE = 0.5;
export const WIDE = GAP * 2;
export const ON = true;
export const BASE = \"api\";
export const USERS = BASE + \"/users\";
export const SIZES: readonly number[] = [1, 2, 3];
export const NAMES = [\"a\", \"b\"];
export const CARD = { gap: GAP, wide: WIDE };
export class Theme { static readonly pad = GAP + 1; static readonly name = \"dark\"; }
export interface Named { name: string }
export let count = 3;
export function near(n: number): number { return n + GAP; }
";
    let main = "import { BASE, CARD, count, GAP as G, near, NAMES, ON, RATE, SIZES, Theme, USERS, WIDE } from \"./lib\";
import { kind, sum } from \"./other\";
function show(): string {
  return `${G / 4} ${RATE} ${WIDE} ${ON ? \"on\" : \"off\"} ${BASE}/x ${USERS} ${CARD.gap} ${CARD.wide}`;
}
function rest(): string {
  return [near(1), SIZES[1], SIZES.length, NAMES.join(), Theme.pad, Theme.name, count, kind(19), sum()].join(\" \");
}
function main() { console.log(show(), rest()); }
";
    let other = "import * as lib from \"./lib\";
export function kind(n: number): string {
  switch (n) { case lib.GAP: return \"gap\"; default: return \"other\"; }
}
export function sum(): number { let s = 0; for (const n of lib.SIZES) s += n; return s; }
";
    let files = [
        ("main.velt", main),
        ("lib.velt", lib),
        ("other.velt", other),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let mut now = lib.to_string();
    for (from, to) in [
        ("GAP = 18", "GAP = 19"),
        ("RATE = 0.5", "RATE = 0.12345"),
        ("GAP * 2", "GAP * 20 + 1"),
        ("ON = true", "ON = false"),
        ("BASE = \"api\"", "BASE = \"other/api\""),
        ("[1, 2, 3]", "[1, 20, 3, 4]"),
        ("[\"a\", \"b\"]", "[\"a\", \"bcd\", \"\"]"),
        ("GAP + 1", "GAP + 100"),
        ("\"dark\"", "\"light\""),
        ("count = 3", "count = 4"),
        ("GAP = 19", "GAP = -7"),
        ("GAP = -7", "GAP = 18"),
    ] {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("lib.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(d.whole, None, "{to}: only what changed is lowered again");
    }
}

/// Its value is in the callers that leave the parameter out.
#[test]
fn an_edited_static_field_named_after_a_comment_is_checked_cold() {
    let lib = "export class Theme { static readonly size = 3; }\n";
    let main = "import { Theme } from \"./lib\";
function g(n: number = Theme./* the */size): number { return n; }
function main() { console.log(g()); }
";
    let mut d = Differential::start(&[("main.velt", main), ("lib.velt", lib)]).expect("it builds");
    let out = d.reload(&[("lib.velt", &lib.replace("= 3", "= 40"))]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
}

/// A symbol is written as a call and is known where it is used, by its description too.
#[test]
fn an_edited_symbol_is_checked_cold() {
    let src = "const KEY = Symbol(\"a\");
function show(): string { return String(KEY.description); }
function main() { console.log(show()); }
";
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &src.replace("\"a\"", "\"b\""))]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
}

/// The initializer of a module-level value is lowered again when its own file is edited, or what it
/// was lowered with is another, and by no other edit: a program has thousands.
#[test]
fn an_edit_lowers_the_initializers_of_its_own_file_alone() {
    let store = "import { first, touch } from \"./lib\";
export const seen: number[] = [first(1)];
export const names = new Map<string, number>([[\"a\", first(2)]]);
export const box = touch({ n: 1, s: \"x\" });
export function put(n: number): void { seen.push(n); names.set(`k${n}`, n); }
";
    let lib = "export interface Box { n: number; s: string }
export const log: string[] = [];
export function first(n: number): number { return n + 1; }
export function touch(b: Box): Box { log.push(b.s); return b; }
";
    let main = "import { box, names, put, seen } from \"./store\";
function show(): string { return `${seen.length} ${names.size} ${box.n} ${box.s}`; }
function main() { put(3); console.log(show()); }
";
    let files = [
        ("main.velt", main),
        ("store.velt", store),
        ("lib.velt", lib),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let slots = |d: &Differential| -> usize {
        assert_eq!(d.whole, None);
        (d.again.iter().filter(|s| s.starts_with("_Gmodule_slot_"))).count()
    };
    let mut edit = |file: &str, text: &str, from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        let out = d.reload(&[(file, &text.replacen(from, to, 1))]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        slots(&d)
    };
    let shown = "${seen.length} ${names.size}";
    assert_eq!(edit("main.velt", main, shown, "${names.size}"), 0);
    // `log`, `lib`'s own, and none that calls its function.
    assert_eq!(edit("lib.velt", lib, "n + 1", "n + 1000"), 1);
    // `seen`, `names` and `box`; the edit of `lib` is undone with it.
    assert!(edit("store.velt", store, "n); names", "n + 1); names") >= 3);
    // `lib`'s is `log`; the edit of `store` is undone with it.
    let twice = "log.push(b.s, b.s);";
    let n = edit("lib.velt", lib, "log.push(b.s);", twice);
    assert!(n <= 4, "{n}: both files at most");
}
