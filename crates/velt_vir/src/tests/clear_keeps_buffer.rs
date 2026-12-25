//! A container that is emptied and filled again in every round allocates in the first only (#6024),
//! also in a program with a `[Symbol.dispose]`, whose elements are dropped from a container that
//! is empty already (`lower/array/clear.rs`).

use super::{interp, std_src};

const CLASSES: &str = "
class Plain { constructor(public n: number) {} }
class Node { next: Node | null = null; kids: Node[] = []; at = new Map<string, Plain>(); }
class Base { n = 1; }
class Sub extends Base { [Symbol.dispose](): void { seen++; } }
class Held { constructor(public by: Disposed) {} }
class Disposed { constructor(public n: number) {} [Symbol.dispose](): void { seen++; } }
class Owner { items: Disposed[] = []; }
type Msg = { k: \"move\"; x: number } | { k: \"say\"; text: string; to: string[] };
type Wide = Msg | { k: \"held\"; by: Disposed };
let seen = 0;
";

/// Allocations of a program that runs `round` as often as said, after `before`.
fn allocations(before: &str, round: &str, rounds: u32) -> usize {
    let src = format!(
        "{CLASSES}
function main() {{
  {before}
  for (let i = 0; i < {rounds}; i++) {{ {round} }}
  console.log(seen >= 0);
}}
"
    );
    let v = crate::lower(&std_src::check_src(&src));
    if let Err(errs) = crate::verify(&v) {
        panic!("{round}: verify failed:\n{}", errs.join("\n"));
    }
    let out = interp::run(&v);
    assert_eq!(out.stdout, "true\n", "{round}: {}", out.stderr);
    assert_eq!(out.allocations, out.frees, "{round}");
    out.allocations
}

/// `round` run again and again allocates nothing after the first rounds.
fn keeps(before: &str, round: &str) {
    assert_eq!(
        allocations(before, round, 40),
        allocations(before, round, 10),
        "{round}"
    );
}

/// [`keeps`] of a list per `(value, type)`, one name each, `round` with `X` and `XS` for the
/// value and the list.
fn lists_keep(lists: &[(&str, &str)], round: &str) {
    let (mut before, mut rounds) = (String::new(), String::new());
    for (i, (value, ty)) in lists.iter().enumerate() {
        before += &format!("const x{i}: {ty} = {value}; const xs{i}: ({ty})[] = [];\n");
        let round = round.replace("XS", &format!("xs{i}"));
        rounds += &round.replace('X', &format!("x{i}"));
    }
    keeps(&before, &rounds);
}

#[test]
fn a_list_emptied_in_each_round_keeps_its_buffer() {
    let lists = [
        ("new Plain(1)", "Plain"),
        ("new Node()", "Node"),
        ("new Sub()", "Base"),
        ("new Disposed(1)", "Disposed"),
        ("new Held(new Disposed(1))", "Held"),
        ("new Plain(1)", "Plain | null"),
        ("new Disposed(1)", "any"),
        ("() => 1", "() => number"),
        ("{ k: \"say\", text: \"a\", to: [\"b\"] }", "Msg"),
        ("{ k: \"move\", x: 1 }", "Wide"),
        ("\"a\"", "string | number | Plain"),
    ];
    lists_keep(&lists, "XS.push(X); XS.push(X); XS.length = 0;\n");
}

/// Only what can reach a dispose is taken out before it is dropped: shortening a list of other
/// objects moves nothing, though the program has one.
#[test]
fn shortening_a_list_without_a_dispose_allocates_nothing() {
    let lists = [
        ("new Plain(1)", "Plain"),
        ("new Node()", "Node"),
        ("{ k: \"move\", x: 1 }", "Msg"),
        ("{ k: \"move\", x: 1 }", "Msg | Plain | null"),
    ];
    lists_keep(
        &lists,
        "XS.push(X); XS.push(X); XS.push(X); XS.length = 1;\n",
    );
}

#[test]
fn a_list_or_map_in_a_field_keeps_its_buffer() {
    let before = "const o = new Owner(); const p = { p: new Owner() }; const x = new Disposed(1);
const m = new Map<number, Disposed>();";
    let round = "o.items.push(x); o.items.length = 0; p.p.items.push(x); p.p.items.truncate(0);
m.set(1, x); m.delete(1);";
    keeps(before, round);
}

/// A dispose gives the field of `this` another list while its own is emptied. The first is in a box
/// of its own, as two fields name one such list, and goes with it: only the other is looked at.
#[test]
fn a_list_replaced_while_it_is_emptied_is_not_written_to_after_it_is_freed() {
    let src = "
import { arrayTruncate } from \"velt/lang/intrinsics\";
class Item {
  constructor(public of: Box | null) {}
  [Symbol.dispose](): void {
    const of = this.of;
    if (of !== null) of.items = [new Item(null)];
  }
}
class Box {
  items: Item[] = [];
  clear(): void { arrayTruncate(this.items, 0); }
}
function main() {
  const b = new Box(), other = new Box();
  other.items = b.items;
  other.items.push(new Item(null));
  console.log(b.items.length);
  other.items = [];
  for (let i = 0; i < 3; i++) {
    b.items = [new Item(b)];
    b.clear();
    console.log(b.items.length);
  }
}
";
    let v = crate::lower(&std_src::check_std_src("clear_probe", src));
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let out = interp::run(&v);
    assert_eq!(out.stdout, "1\n1\n1\n1\n", "{}", out.stderr);
    assert_eq!(out.allocations, out.frees);
}

/// A dispose makes a list of lists grow while one in it is emptied, where no method's `this` keeps
/// that one in its place: the place is not looked at again.
#[test]
fn a_list_moved_while_it_is_emptied_is_not_looked_at_again() {
    let src = "
import { arrayTruncate } from \"velt/lang/intrinsics\";
class Item {
  constructor(public of: Rows) {}
  [Symbol.dispose](): void {
    for (let i = 0; i < 20; i++) this.of.rows.push([]);
  }
}
class Rows { rows: Item[][] = []; }
function clear(r: Rows): void { arrayTruncate(r.rows[r.rows.length - 1]!, 0); }
function main() {
  const r = new Rows();
  for (let i = 0; i < 2; i++) {
    r.rows.push([new Item(r)]);
    clear(r);
    console.log(r.rows.length);
  }
}
";
    let v = crate::lower(&std_src::check_std_src("clear_probe", src));
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let out = interp::run(&v);
    assert_eq!(out.stdout, "21\n42\n", "{}", out.stderr);
    assert_eq!(out.allocations, out.frees);
}
