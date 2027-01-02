//! A component comes and goes: a variable of the module state more or fewer, and an implementation of the
//! interfaces its library asks for. The slots there were keep their places and keys (velt_sema
//! `closure_names/slots.rs`), the implementations their numbers (`kept_numbers.rs`).

use super::differential::{Differential, Reload};

/// Each save like a cold build, as `Differential` asks; the saves that were checked cold, and those that lowered
/// the program whole.
fn saves(d: &mut Differential, texts: &[(&str, String)]) -> Vec<String> {
    let mut out = vec![];
    for (what, text) in texts {
        match d.reload(&[("main.velt", text)]) {
            Reload::Warm => out.extend(d.whole.take().map(|why| format!("{what}: whole: {why}"))),
            Reload::Refused(why) => out.push(format!("{what}: cold: {why}")),
        }
    }
    out
}

/// What a program with a small library of components has: a component more makes its props' types implement what
/// the library asks of them.
const KIT: &str = r#"interface Props { key?: string }
interface Node { text: string }
interface View { draw(): Node }
class Host<P> implements View {
  constructor(public props: P, public f: (p: P) => Node) {}
  draw(): Node { return this.f(this.props); }
}
function component<P>(f: (p: P) => Node): (p: P) => View { return (p: P) => new Host<P>(p, f); }
function text(s: string): Node { return { text: s }; }
function all(views: View[]): string { return views.map((v) => v.draw().text).join(" "); }
function shown(x: any): string { const v: View = x; return v.draw().text; }
interface TitleProps { title: string }
const Title = component<TitleProps>((p) => text(`[${p.title}]`));
function main() {
  const t = Title({ title: "a" });
  console.log(all([t]), shown(t));
}
"#;

/// The saves that lowered the program whole, of a component that comes before `place`, is used, edited, and goes.
fn a_component(place: &str) -> Vec<String> {
    let count = "interface CountProps { n: number }\nconst Count = component<CountProps>((p) => text(`n ${p.n}`));\n";
    let mut d = Differential::start(&[("main.velt", KIT)]).expect("the program builds");
    d.handed = true;
    let alone = KIT.replacen(place, &format!("{count}{place}"), 1);
    let used = alone.replace("all([t])", "all([t, Count({ n: 3 })])");
    let cast = used.replace("shown(t)", "shown(t), shown(Count({ n: 4 }))");
    let edited = cast.replace("`n ${p.n}`", "`m ${p.n + 1}`");
    let second = count.replace("Count", "Sum");
    let two = edited.replacen(place, &format!("{second}{place}"), 1);
    let both = two.replace("all([t,", "all([t, Sum({ n: 9 }),");
    let texts = [
        ("alone", alone.clone()),
        ("used", used.clone()),
        ("cast", cast),
        ("edited", edited),
        ("two", two),
        ("both used", both.clone()),
        ("renamed", both.replace("Sum", "Total")),
        ("one", used),
        ("unused", alone),
        ("gone", KIT.to_string()),
    ];
    saves(&mut d, &texts)
}

#[test]
fn a_component_more_keeps_the_lowering() {
    for place in ["interface TitleProps", "const Title", "function main"] {
        // The last one takes the type of its props with it.
        let whole = ["gone: whole: the edit changes the interface of the program's shapes"];
        assert_eq!(a_component(place), whole, "before {place}");
    }
}

/// In a program that views objects as other types, a type more is one more whose objects may be viewed: who
/// converts to the type they are viewed at is lowered again, and no other.
#[test]
fn a_type_more_whose_objects_are_viewed_keeps_the_lowering() {
    let lib = "export interface Named { name: string; at?: number }
export function named(x: any): string { const n: Named = x; n.name += \"!\"; return n.name; }
export function other(x: number): number { return x * 2; }
";
    let src = "import { named, other } from \"./lib\";
interface Page { name: string; path: string }
function main() {
  const page: Page = { name: \"home\", path: \"/\" };
  console.log(named(page), page.name, other(2));
}
";
    let mut d = Differential::start(&[("main.velt", src), ("lib.velt", lib)]).expect("it builds");
    d.handed = true;
    let more = "interface Card { name: string; size: number }
function card(size: number): string { const c: Card = { name: \"card\", size }; return named(c) + c.name; }
";
    let used = |src: &str| src.replace("other(2)", "other(2), card(3)");
    let with = src.replace("function main", &format!("{more}function main"));
    let two = used(&with).replace(
        "function main",
        &format!(
            "{}function main",
            more.replace("Card", "Tile").replace("card(", "tile(")
        ),
    );
    let texts = [
        ("used", used(&with)),
        (
            "edited",
            used(&with).replace("return named(c)", "return \"a \" + named(c)"),
        ),
        ("two", two.replace("card(3)", "card(3), tile(4)")),
        ("gone", src.to_string()),
    ];
    let mut again = vec![];
    let mut all = vec![];
    for (what, text) in texts {
        all.extend(saves(&mut d, &[(what, text)]));
        again.push((
            what,
            d.again
                .iter()
                .any(|f| velt_vir::mangle::demangle(f).contains("other")),
        ));
    }
    // (They were the only objects of the program that keep keys their type lacks.)
    assert_eq!(
        all,
        ["gone: cold: the edit changes the program's extra keys"]
    );
    assert!(again.iter().all(|(_, other)| !other), "{again:?}");
}

/// A module constant more of a class' makes other code reach its objects: a function elsewhere that took one for
/// its own is lowered again.
#[test]
fn a_constant_more_of_a_type_that_functions_are_given() {
    let lib = "export class Point { constructor(public x: number, public y: number) {} }
export function moved(p: Point, by: number, tick: () => void): number { const a = p.x; tick(); return a + p.x * by; }
export function held(p: Point): () => number { return () => p.x; }
";
    let src = "import { Point, moved } from \"./lib\";
const first = [1, 2].map((n) => n * 2);
function main() {
  console.log(first.length);
  const p = new Point(1, 2);
  console.log(moved(p, 2, () => {}));
}
";
    let mut d = Differential::start(&[("main.velt", src), ("lib.velt", lib)]).expect("it builds");
    d.handed = true;
    let constant = src.replace(
        "function main",
        "const origin = new Point(5, 6);\nfunction main",
    );
    let used = constant.replace("() => {}", "() => { origin.x = 7; }");
    let texts = [
        ("alone", constant),
        ("used", used.clone()),
        ("given", used.replace("moved(p,", "moved(origin,")),
    ];
    let all = saves(&mut d, &texts);
    assert!(all.is_empty(), "{all:#?}");
    assert_eq!(d.spliced, 3);
}

/// Saves at random of a program with two files of components: one comes, goes, is renamed, used or not, edited, two
/// at once; and a `let` and a class' constant do. Each is as a cold build of it.
#[test]
fn random_saves_of_components_are_as_cold_builds() {
    let (cold, whole) = random_saves(SEED, 40);
    eprintln!("{} checked cold: {cold:#?}", cold.len());
    // Those that are checked from the kept check are lowered into the kept lowering.
    assert!(whole.is_empty(), "{whole:#?}");
    assert!(cold.len() <= 20, "{cold:#?}");
}

const SEED: u64 = 8276;

/// What [`random_saves`] has in a file, by a number: a name, and what it is.
#[derive(Clone, Copy, PartialEq)]
enum Item {
    /// A component whose text is the number's.
    Component(u32),
    Number(u32),
    Point(u32),
}

/// `count` saves by `seed`: those that were checked cold, and those that lowered the program whole, and why.
fn random_saves(seed: u64, count: usize) -> (Vec<String>, Vec<String>) {
    let mut at = seed;
    let mut random = move |below: usize| {
        // (Xorshift: the same on every machine.)
        at ^= at << 13;
        at ^= at >> 7;
        at ^= at << 17;
        (at % below as u64) as usize
    };
    let kit = KIT.split("interface TitleProps").next().unwrap_or_default();
    let kit = kit.replace("interface ", "export interface ");
    let kit = kit.replace("\nfunction ", "\nexport function ") + POINT;
    // Of each file: its items, with their names, and which of them it uses.
    let mut files: [Vec<(u32, Item, bool)>; 2] = Default::default();
    let mut next = 0;
    let mut add = |items: &mut Vec<(u32, Item, bool)>, random: &mut dyn FnMut(usize) -> usize| {
        next += 1;
        let n = random(5) as u32;
        let item = match random(4) {
            0 => Item::Number(n),
            1 => Item::Point(n),
            _ => Item::Component(n),
        };
        items.insert(random(items.len() + 1), (next, item, random(3) > 0));
    };
    for items in &mut files {
        for item in [Item::Component(1), Item::Number(2), Item::Point(3)] {
            add(items, &mut random);
            if let Some(last) = items.last_mut() {
                (last.1, last.2) = (item, true);
            }
        }
    }
    let texts = |files: &[Vec<(u32, Item, bool)>; 2]| -> Vec<(String, String)> {
        vec![
            ("main.velt".into(), MAIN.into()),
            ("first.velt".into(), part("first", &files[0])),
            ("second.velt".into(), part("second", &files[1])),
            ("kit.velt".into(), kit.clone()),
        ]
    };
    let first = texts(&files);
    let refs: Vec<(&str, &str)> = first.iter().map(|(n, t)| (&**n, &**t)).collect();
    let mut d = Differential::start(&refs).expect("the program builds");
    d.handed = true;
    let (mut cold, mut whole) = (vec![], vec![]);
    for save in 0..count {
        let mut did = vec![];
        for _ in 0..1 + random(5) / 4 {
            let items = &mut files[random(2)];
            let i = random(items.len().max(1));
            did.push(match random(if items.is_empty() { 1 } else { 7 }) {
                0 | 1 => {
                    add(items, &mut random);
                    "one more"
                }
                2 if items.len() > 1 => {
                    items.remove(i);
                    "one fewer"
                }
                3 => {
                    items[i].0 += 100;
                    "a rename"
                }
                4 => {
                    items[i].2 = !items[i].2;
                    "used or not"
                }
                _ => {
                    items[i].1 = match items[i].1 {
                        Item::Component(n) => Item::Component(n + 1),
                        Item::Number(n) => Item::Number(n + 1),
                        Item::Point(n) => Item::Point(n + 1),
                    };
                    "an edit"
                }
            });
        }
        let now = texts(&files);
        let refs: Vec<(&str, &str)> = now.iter().map(|(n, t)| (&**n, &**t)).collect();
        eprintln!("save {save}: {did:?}");
        match d.reload(&refs) {
            Reload::Warm => {
                whole.extend(d.whole.take().map(|why| format!("{save} {did:?}: {why}")));
            }
            Reload::Refused(why) => cold.push(format!("{save} {did:?}: {why}")),
        }
    }
    (cold, whole)
}

const POINT: &str = "export class Point { constructor(public x: number) {} }
export function moved(p: Point, tick: () => void): number { const a = p.x; tick(); return a + p.x; }
";

const MAIN: &str = "import { all } from \"./kit\";
import { first } from \"./first\";
import { second } from \"./second\";
function main() { console.log(all(first()), all(second())); }
";

/// The text of a file with `items`, which exports the function `name`.
fn part(name: &str, items: &[(u32, Item, bool)]) -> String {
    let mut text = "import { component, moved, Point, text, View } from \"./kit\";\n".to_string();
    let (mut views, mut sum) = (vec![], vec!["0".to_string()]);
    for (i, item, used) in items {
        match item {
            Item::Component(n) => {
                text += &format!(
                    "interface Props{i} {{ n: number }}\nconst C{i} = component<Props{i}>((p) => text(`{n} ${{p.n + {n}}}`));\n"
                );
                views.extend(used.then(|| format!("C{i}({{ n: {n} }})")));
            }
            Item::Number(n) => {
                text += &format!("let n{i} = {n};\n");
                sum.extend(used.then(|| format!("n{i}++")));
            }
            Item::Point(n) => {
                text += &format!("const p{i} = new Point({n});\n");
                sum.extend(used.then(|| format!("moved(p{i}, () => {{ p{i}.x += 1; }})")));
            }
        }
    }
    text + &format!(
        "export function {name}(): View[] {{\n  const n = {};\n  const views: View[] = [{}];\n  views.push(component<{{ n: number }}>((p) => text(`sum ${{p.n}}`))({{ n }}));\n  return views;\n}}\n",
        sum.join(" + "),
        views.join(", ")
    )
}
