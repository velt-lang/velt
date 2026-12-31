//! What an edited body borrows through a value, or moves out of one (velt_vir `boxing/told.rs`): a pair of a
//! container's type and a part's that no code had matters to the counted types alone.

use super::differential::{Differential, Reload};

/// Reloads `main` with `to` for `from`, and says why all was lowered again if it was. (Each version is
/// compared with the cold one.)
fn whole_after(main: &str, from: &str, to: &str) -> Option<String> {
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    let edited = main.replacen(from, to, 1);
    assert_ne!(edited, main, "{from}");
    let out = d.reload(&[("main.velt", &edited)]);
    assert!(matches!(out, Reload::Warm), "{from}: {out:?}");
    d.whole.clone()
}

/// All was lowered again because a type is counted that wasn't, or shared where none of it was, and for nothing else.
fn counted(whole: Option<String>) {
    let counts = |why: &String| why.contains("counts other types") || why.contains("(shares)");
    assert!(whole.as_ref().is_some_and(counts), "{whole:?}");
}

/// A component's text that was only copied has a method called on it: the first borrow of a string through
/// these props. It counts nothing that wasn't, so no other function is lowered again.
#[test]
fn a_first_borrow_through_a_type_lowers_the_edited_body_alone() {
    let main = "type Props = { says: string; size: number };
type Other = { title: string };
const heading = (props: Props): string => `<${props.size}>${props.says}`;
const other = (props: Other): string => props.title.toUpperCase().toLowerCase() + props.title.slice(1);
function main() {
  const props: Props = { says: \"Hello\", size: 2 };
  console.log(heading(props), heading({ says: \"b\", size: 1 }), other({ title: \"T\" }), props.says);
}
";
    for to in [
        "${props.says.toUpperCase().toLowerCase()}",
        "${props.says.slice(1)}",
    ] {
        assert_eq!(whole_after(main, "${props.says}", to), None, "{to}");
    }
}

/// One through an object that several values own keeps the part alive by sharing it: its type is counted then,
/// which it wasn't, and every function may be lowered otherwise.
#[test]
fn a_first_borrow_that_counts_a_type_lowers_whole() {
    let main = "class Leaf { n = 1; }
class Node { leaf = new Leaf(); n = 1; set(): number { this.leaf = new Leaf(); return 1; } }
function sum(l: Leaf, k: number): number { return l.n + k; }
function use(a: Node, b: Node): number { return a.set() + b.set(); }
function main() {
  const one = new Node();
  const all = [one, one];
  console.log(use(one, all[1]), all.length, sum(new Leaf(), one.set()));
}
";
    counted(whole_after(
        main,
        "a.set() + b.set()",
        "a.set() + sum(a.leaf, b.set())",
    ));
}

/// The same of a part moved out of a value, in a program that compares objects of a type: alone where the part's
/// type is counted already, and whole where it is by this.
#[test]
fn a_first_part_moved_out_counts_as_its_container_does() {
    let known = "type Part = { n: number; s: string };
type Whole = { part: Part; k: number };
function same(a: Part, b: Part): boolean { return a === b; }
function made(k: number): Whole { return { part: { n: k, s: \"s\" }, k }; }
function take(k: number): number { const p = made(k).k; return p; }
function main() {
  const one: Part = { n: 1, s: \"s\" };
  const all = [one, one];
  console.log(take(1), take(2), same(one, all[1]), same(made(1).part, one));
}
";
    for to in [
        "[made(k).part].length",
        "made(k).part.n + [made(1).part].length",
    ] {
        assert_eq!(whole_after(known, "made(k).k", to), None, "{to}");
    }
    let new = "type Kept = { part: { s: string }; k: number };
function same(a: Kept, b: Kept): boolean { return a === b; }
function made(k: number): Kept { return { part: { s: \"s\" + k }, k }; }
function take(k: number): number { const p = made(k).k; return p; }
function main() {
  const one: Kept = { part: { s: \"s\" }, k: 1 };
  const all = [one, one];
  console.log(same(one, all[1]), take(2));
}
";
    let to = "const q = made(k).part; const p = q.s.length;";
    counted(whole_after(new, "const p = made(k).k;", to));
}

/// A borrow through a type that isn't counted waits: the save that brings it lowers its body alone, and a later
/// one that shares the type's objects, and so counts it, lowers all with it.
#[test]
fn a_borrow_through_a_type_counted_by_a_later_save_is_found_then() {
    let first = "type Props = { says: string; size: number };
type Other = { title: string };
const heading = (props: Props): string => `<${props.size}>${props.says}`;
const other = (props: Other): string => props.title.toUpperCase().toLowerCase() + props.title.slice(1);
function grown(a: Props, b: Props): number { a.size += 1; a.says += \"!\"; return b.size; }
function run(): number { const one: Props = { says: \"o\", size: 1 }; const two: Props = { says: \"t\", size: 1 }; return grown(one, two) + one.size; }
function main() { console.log(run(), heading({ says: \"b\", size: 1 }), other({ title: \"T\" })); }
";
    let borrowed = first.replacen("${props.says}", "${props.says.toUpperCase()}", 1);
    let two = "const two: Props = { says: \"t\", size: 1 }";
    let shared = borrowed.replacen(two, "const two = one", 1);
    assert!(shared != borrowed && borrowed != first);
    let mut d = Differential::start(&[("main.velt", first)]).expect("the program builds");
    let out = d.reload(&[("main.velt", borrowed.as_str())]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert_eq!(d.whole, None);
    let out = d.reload(&[("main.velt", shared.as_str())]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    counted(d.whole.clone());
}
