//! Warm reloads of a program whose functions were lowered by what others store.

use super::{Differential, Reload};

/// `loop` and `one`, in a file no edit touches, hold the array of a field during a call of `touch` only
/// where `touch` may give the field another: what `touch` stores is all they read of it. Each version
/// is the cold build's, and only they are lowered again for it, also when the answer changes twice.
#[test]
fn an_edit_of_what_a_function_stores_lowers_who_reads_it_again() {
    let util = "export class Box { xs: string[] = [\"a\", \"b\"]; ys: string[] = []; n = 0; }
export function put(b: Box): void { b.xs = [\"c\", `e${b.n}`]; b.ys = [`y${b.n}`]; b.n = 1; }
export function touch(b: Box, i: number): number {
  b.n += 1;
  if (b.n % 3 === 0) { b.ys = [`q${i}`, \"r\", \"s\"]; }
  return i;
}
";
    let main = "import { Box, put, touch } from \"./util\";
function loop(b: Box): number {
  let t = 0;
  for (let i = 0; i < b.xs.length; i++) { t += b.xs[i].length; t += touch(b, i); }
  return t;
}
function one(b: Box): string {
  const s = b.xs[0];
  const n = touch(b, 0);
  return `${s} ${n} ${b.xs[0]}`;
}
function main() {
  const b = new Box();
  const fs: (() => void)[] = [() => put(b)];
  fs[process.argv.length > 99 ? 1 : 0]();
  console.log(loop(b), one(b));
}
";
    let other = util.replace("b.ys = [`q", "b.xs = [`q");
    assert_ne!(other, util);
    let mut d = Differential::start(&[("main.velt", main), ("util.velt", util)])
        .expect("the program builds");
    for (i, text) in [other.as_str(), util, &other, util].iter().enumerate() {
        let out = d.reload(&[("util.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{i}: {out:?}");
        assert_eq!(d.whole, None, "{i}");
    }
}

/// `deepEqual` hands its own arguments on, which lowering knows by the calls of the program at hand:
/// with those of the one before, what it may run was another answer after each reload, and the
/// program was lowered whole.
#[test]
fn an_edit_elsewhere_leaves_what_deep_equal_stores() {
    let lib = "export class B { m: Map<string, () => number> = new Map(); }
export function same(b: B, c: B): boolean { return deepEqual(b.m, c.m); }
export function put(b: B, c: B): void { b.m = c.m; }
";
    let main = "import { B, put, same } from \"./lib\";
function main() {
  const b = new B();
  const c = new B();
  if (process.argv.length > 99) { put(b, c); }
  console.log(label(1), same(b, c));
}
function label(n: number): string { return `v1 ${n > 0}`; }
";
    let mut d =
        Differential::start(&[("main.velt", main), ("lib.velt", lib)]).expect("the program builds");
    for to in ["v2 ${n > 0} ${n > 1}", "v3 ${n > 0}"] {
        let now = main.replace("v1 ${n > 0}", to);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert_eq!(d.whole, None);
    }
}

/// `add` holds the array of an atomic while `arg` runs, and only when `arg`'s own body gives a field
/// of that class another array: the names of the fields it stores are the same before the edit.
/// (`renew` gives lowering all it learns of the program otherwise.)
#[test]
fn an_edit_of_a_body_lowers_who_looked_into_it_again() {
    let lib = "export class P { at: Atomic<u64>[] = [new Atomic<u64>(1)]; n: number = 0; }
export class Q { at: number[] = [1]; n: number = 0; }
export function renew(p: P, q: Q): u64 { p.at = [new Atomic<u64>(2)]; q.at = []; return 1; }
export function arg(p: P, q: Q): u64 { p.n = 1; q.n = 1; q.at = []; return 5; }
";
    let main = "import { P, Q, arg, renew } from \"./lib\";
function add(p: P, q: Q, more: boolean): u64 {
  const w = p;
  if (more) { return w.at[0]!.add(renew(p, q)); }
  return w.at[0]!.add(arg(p, q));
}
function main() {
  const p = new P();
  console.log(add(p, new Q(), process.argv.length > 99), p.at.length);
}
";
    let mut d =
        Differential::start(&[("main.velt", main), ("lib.velt", lib)]).expect("the program builds");
    let edited = lib.replace("q.at = []; return 5", "p.at = []; return 5");
    for (version, text) in [("stores", edited.as_str()), ("back", lib)] {
        // The summary says the program's declarations changed, and leaves the save to the cold front
        // end: this is about the lowering.
        d.interfaces = None;
        let out = d.reload(&[("lib.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{version}: {out:?}");
        assert_eq!(d.whole, None, "{version}");
    }
}

/// A closure that captures another variable tells lowering nothing it didn't know (the program has a
/// closure of that function type there), and still the counted types may be others: `a` then owns itself
/// through it. Capturing one more value of a type it captured before changes none.
#[test]
fn an_edit_of_what_a_closure_captures_counts_again() {
    // (`Ring`: the program has the cycle collector before.)
    let main = "class Ring { next: Ring | null = null; }
class Leaf { n: number = 2; }
class Node { run: (() => number) | null = null; n: number = 1; }
function make(): number {
  const a = new Node();
  const b = new Leaf();
  const c = new Leaf();
  a.run = () => b.n;
  return (a.run?.() ?? 0) + a.n + b.n + c.n;
}
// (Nodes have two owners before, and a closure of another type captures one.)
function both(): number {
  const n = new Node();
  const m = [n, n];
  const add = (k: number) => n.n + k;
  return add(m[0].n) + m[1].n;
}
function main() {
  const r = new Ring();
  r.next = r;
  console.log(make(), both(), r.next === r);
}
";
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    let other = main.replace("() => b.n", "() => c.n");
    let out = d.reload(&[("main.velt", &other)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert_eq!(d.whole, None);
    let ring = main.replace("() => b.n", "() => a.n");
    let out = d.reload(&[("main.velt", &ring)]);
    let said = format!("{out:?} {:?}", d.whole);
    assert!(said.contains("counts other types"), "{said}");
    // And from there, where the closure owns nothing that leads back. (It shares a Leaf again, which is seen
    // before the types are counted.)
    let out = d.reload(&[("main.velt", main)]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert!(d.whole.is_some(), "every function is lowered again");
}

/// `touch` calls a function an object holds, which is known only while no code hands the object on. Which
/// code does is counted from the edited functions alone: from a version that begins to, one that does
/// twice, and one that stops, each is the cold build's.
#[test]
fn an_edit_that_hands_an_object_of_functions_on() {
    let util = "export class Box { xs: string[] = [\"a\", \"b\"]; n = 0; }
type Ops = { next: (b: Box) => number };
const ops: Ops = { next: (b: Box) => { b.n += 1; return b.n; } };
export function touch(b: Box): number { return ops.next(b); }
function given(o: Ops): void { o.next = (b: Box) => { b.xs = [`x${b.n}`, \"y\"]; return 7; }; }
export function edited(): void { console.log(\"plain\"); }
";
    let main = "import { Box, edited, touch } from \"./util\";
function loop(b: Box): number {
  let t = 0;
  for (let i = 0; i < b.xs.length; i++) { t += b.xs[i].length; t += touch(b); }
  return t;
}
function main() {
  const b = new Box();
  edited();
  console.log(loop(b), b.xs.join());
}
";
    let mut d = Differential::start(&[("util.velt", util), ("main.velt", main)])
        .expect("the program builds");
    let once = util.replace(
        "console.log(\"plain\");",
        "console.log(\"once\"); given(ops);",
    );
    let twice = once.replace("given(ops);", "given(ops); given(ops);");
    for version in [once.as_str(), &twice, &once, util] {
        // (The summary leaves another use of a module's variable to the cold front end.)
        d.interfaces = None;
        let out = d.reload(&[("util.velt", version)]);
        assert!(matches!(out, Reload::Warm), "{out:?} {:?}", d.whole);
    }
}

/// The kind a printed function value shows is found in a table of all of them (`Glue::FnKind`): a
/// generator that is a value from an edit on is in it.
#[test]
fn an_edit_that_makes_a_generator_a_value_prints_its_kind() {
    let main = "function* count(): Generator<number> { yield 1; }
function plain(): number { return 1; }
function show(f: any): void { console.log(f); }
function main() {
  let n = 0;
  for (const k of count()) { n += k; }
  show(plain);
  console.log(n);
}
";
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    let both = main.replace("console.log(n);", "show(count); console.log(n);");
    for text in [both.as_str(), main] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?} {:?}", d.whole);
    }
}

/// An edit by which a closure captures the object that holds it: the program needs the cycle collector from
/// then on, whose code no part of it had.
#[test]
fn an_edit_that_makes_the_first_ring_asks_for_the_collector() {
    let main = "class Leaf { n: number = 2; }
class Node { run: (() => number) | null = null; n: number = 1; }
function main() {
  const a = new Node();
  const b = new Leaf();
  a.run = () => b.n;
  console.log(a.run?.() ?? 0, a.n, b.n);
}
";
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &main.replace("() => b.n", "() => a.n"))]);
    let whole = d.whole.as_deref().unwrap_or_default();
    assert!(matches!(out, Reload::Warm), "{out:?} {whole}");
    assert!(whole.contains("cycle_adopt"), "{whole}");
}
