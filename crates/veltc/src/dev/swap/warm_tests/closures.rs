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
    for text in [with.as_str(), first.as_str(), app] {
        let out = d.reload(&[("buttons.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}: {text}");
    }
}
