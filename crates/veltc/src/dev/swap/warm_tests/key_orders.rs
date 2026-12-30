//! Edits of the keys an object literal writes: the order a type's keys are listed in is agreed on by all its literals
//! (velt_sema `key_order.rs`), and only another order is news for the rest of the program.

use super::differential::{Differential, Reload};

const PAGE: &str = "type Style = { gap?: number; pad?: number; left?: number; name: string };
type Told = { a: number; b?: number; c?: number };
function shown(s: Style): string { return Object.keys(s).join() + JSON.stringify(s); }
function told(t: Told): string { return JSON.stringify(t); }
function page(n: number): string {
  const top: Style = { gap: 1, name: \"top\" };
  const side: Style = { gap: 1, left: n, name: \"side\" };
  return shown(top) + shown(side);
}
function row(n: number): string { const t: Told = { a: n, c: 2 }; return told(t); }
function main() { console.log(page(3), row(4)); }
";

/// One key more in a literal, in the order the others have: a page's style gets a property.
#[test]
fn a_key_more_in_the_same_order_lowers_nothing_else() {
    let mut d = Differential::start(&[("main.velt", PAGE)]).expect("the program builds");
    for (from, to) in [
        ("{ gap: 1, name", "{ gap: 1, pad: 2, name"),
        ("left: n, name", "pad: n * 2, left: n, name"),
        ("{ a: n, c: 2 }", "{ a: n, b: 3, c: 2 }"),
        ("{ a: n, c: 2 }", "{ a: n }"),
    ] {
        assert_eq!(PAGE.matches(from).count(), 1, "{from}");
        for text in [PAGE.replacen(from, to, 1), PAGE.to_string()] {
            let out = d.reload(&[("main.velt", &text)]);
            assert!(matches!(out, Reload::Warm), "{out:?}: {to}");
            assert_eq!(d.whole, None, "{to}");
        }
    }
}

/// Another order, which `Object.keys` and `JSON.stringify` of any object of the type list from then on, or one of
/// each object's own: the code that lists them is made again.
#[test]
fn another_order_is_listed_by_all() {
    let mut d = Differential::start(&[("main.velt", PAGE)]).expect("the program builds");
    for (from, to) in [
        ("left: n, name", "left: n, pad: 5, name"),
        (
            "{ gap: 1, name",
            "{ name: \"x\", gap: 1, pad: 1 }; const more: Style = { gap: 1, name",
        ),
        ("{ a: n, c: 2 }", "{ c: 2, a: n }"),
        ("{ a: n, c: 2 }", "{ a: n, c: 2, b: 1 }"),
    ] {
        assert_eq!(PAGE.matches(from).count(), 1, "{from}");
        for text in [PAGE.replacen(from, to, 1), PAGE.to_string()] {
            // (A warm program is compared with the cold one by the reload itself.)
            let out = d.reload(&[("main.velt", &text)]);
            assert!(!matches!(out, Reload::Warm) || d.whole.is_some(), "{to}");
        }
    }
}

/// The first save of a program that turns a literal round: nothing in the bodies says so, and each way to list the
/// keys has to show it. The two literals of one type are in two files.
#[test]
fn a_literal_turned_round_shows_in_every_listing() {
    let kit = "export type Told = { a: number; b?: number; c?: number };
export function made(n: number): Told { return { a: n, c: 1 }; }
export function json(t: Told): string { return JSON.stringify(t); }
";
    let main = "import { json, made, Told } from \"./kit\";
type Own = { x: number; y?: number; z?: number };
type Shown = { p: number; q?: number; r?: number };
function keys(o: Own): string { let s = \"\"; for (const k in o) s += k; return s + Object.keys(o).join(); }
function main() {
  const t: Told = { a: 4, c: 2 };
  const o: Own = { x: 1, z: 3 };
  const s: Shown = { p: 1, r: 3 };
  console.log(json(t), json(made(1)), keys(o), s);
}
";
    for (from, to) in [
        ("{ a: 4, c: 2 }", "{ c: 2, a: 4 }"),
        ("{ x: 1, z: 3 }", "{ z: 3, x: 1 }"),
        ("{ p: 1, r: 3 }", "{ r: 3, p: 1 }"),
    ] {
        let mut d = Differential::start(&[("main.velt", main), ("kit.velt", kit)]).expect("builds");
        for text in [main.replacen(from, to, 1), main.to_string()] {
            let out = d.reload(&[("main.velt", &text)]);
            assert_eq!(d.literals, 0, "{to}: {out:?}");
        }
    }
    // And in the file the program's root doesn't have.
    let mut d = Differential::start(&[("main.velt", main), ("kit.velt", kit)]).expect("builds");
    let turned = kit.replacen("{ a: n, c: 1 }", "{ c: 1, a: n }", 1);
    d.reload(&[("kit.velt", &turned)]);
    assert_eq!(d.literals, 0);
}

/// Literals of one type that take each other's order in one save: together they write the orders they wrote before.
#[test]
fn literals_that_take_each_others_order_show() {
    let of = |all: [&str; 4], made: &str| {
        let [x, y, z, w] = all;
        format!(
            "type T = {{ a: number; b: number; c: number }};
function keys(t: T): string {{ return Object.keys(t).join() + JSON.stringify(t); }}
function same<U>(v: U, n: number): string {{ const t: T = {w}; return `${{v}}` + keys(t); }}
function main() {{
  const x: T = {x};
  const y: T = {y};
  const z: T = {z};{made}
  console.log(keys(x), keys(y), keys(z), same(\"s\", 1), same(2, 2));
}}
"
        )
    };
    let (abc, bca, cab) = (
        "{ a: 1, b: 2, c: 3 }",
        "{ b: 2, c: 3, a: 1 }",
        "{ c: 3, a: 1, b: 2 }",
    );
    let first = of([abc, bca, cab, abc], "");
    let mut d = Differential::start(&[("main.velt", &first)]).expect("builds");
    for (text, what) in [
        (of([bca, abc, cab, abc], ""), "two"),
        (of([cab, bca, abc, abc], ""), "two that aren't neighbours"),
        (of([bca, cab, abc, abc], ""), "all three"),
        (of([bca, bca, cab, abc], ""), "one as another has it"),
        (of([bca, abc, abc, cab], ""), "one in a generic function"),
        (of([abc, cab, bca, abc], ""), "all three again"),
        // One is gone and another comes, which writes as the one that is gone did.
        (
            of(
                [abc, bca, abc, abc],
                &format!("\n  const more: T = {cab}; keys(more);"),
            ),
            "one more",
        ),
        (first.clone(), "back"),
    ] {
        let out = d.reload(&[("main.velt", &text)]);
        assert_eq!(d.literals, 0, "{what}: {out:?}");
    }
    // Values alone, each literal in its order.
    let out = d.reload(&[("main.velt", &first.replace("a: 1", "a: 10"))]);
    assert_eq!(d.literals, 1, "{out:?}");
}
