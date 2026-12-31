//! Edits of a literal that is given to something (velt_sema `kept_shape.rs`): a function value, a method, a
//! function of std's.

use super::differential::{Differential, Reload};
use super::literals::taken;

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
