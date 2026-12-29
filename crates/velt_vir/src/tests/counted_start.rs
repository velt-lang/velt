//! A debug build starts from the counted types its last one left (`lower_started`): one pass, and
//! the program a first build gives.

use std::collections::BTreeSet;

use crate::lower::{ignoring_errors_of, PASSES};
use crate::{lower_started, CountedSeed, LowerOptions};

use super::can_throw_missed::PROGRAM as THROWS;
use super::counted_seed::{
    lower, reads, writes, COLLECTED, TWIN, V1, V3_FN_COMPARED, V3_PLAIN as V3, WALK_V1, WALK_V2,
    WEAKREF_V1, WEAK_V1, WEAK_V2,
};
use super::std_src::check_src_for;

/// The program as the build after `last`'s lowers it (`lower_started`): its text, the seed it
/// leaves, as the text the build cache holds, and the passes.
pub(super) fn build(src: &str, last: Option<&str>) -> (String, String, usize) {
    build_for(src, last, None)
}

/// [`build`] for the target triple `target` (`None`: this machine's).
fn build_for(src: &str, last: Option<&str>, target: Option<&str>) -> (String, String, usize) {
    let hir = check_src_for(src, target);
    let seed = last.and_then(CountedSeed::from_text);
    let opts = LowerOptions {
        counted_seed: seed.as_ref(),
        shapes: true,
        target,
        ..Default::default()
    };
    let before = PASSES.with(|n| n.get());
    let (program, seed) = lower_started(&hir, &opts).expect("lowered");
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let passes = PASSES.with(|n| n.get()) - before;
    (program.to_string(), seed.to_text(), passes)
}

/// Views of records read through `any`: instances shared by shape, whose types have placeholders
/// (lower/shape/). They have no name another build knows.
pub(super) const SHAPED: &str = "type A = { a: number; b: string };
type B = { c: string; d: number };
function main() {
  const ra: any = [{ a: 1, b: \"x\" }];
  const rb: any = [{ c: \"y\", d: 2 }];
  const va = ra as A[];
  const vb = rb as B[];
  console.log(va[0].a + vb[0].d);
}
";

/// A second debug build lowers the program once, and gives the program the first gave.
#[test]
fn a_build_starts_from_the_last_ones_counted_types() {
    for src in [
        V1,
        TWIN,
        SHAPED,
        CELLS,
        COLLECTED,
        WEAK_V1,
        WALK_V1,
        PROXIED,
        LOCKED,
        MAPPED,
        FOUND_EARLY,
        MADE,
        SPELLED_ALIKE,
        SPELLED_ALIKE_UNIONS,
    ] {
        let (first, left, _) = build(src, None);
        let (second, again, passes) = build(src, Some(&left));
        assert!(second == first, "the same program: {src}");
        assert_eq!(again, left);
        // A lock that only a weak class makes exclusive: always from nothing.
        match [WEAK_V1, WALK_V1].contains(&src) {
            true => assert_eq!(left, CountedSeed::default().to_text(), "{src}"),
            false => assert_eq!(passes, 1, "the last build's types are the program's: {src}"),
        }
    }
}

/// A pass that finds an error to leave a function said to throw nothing (can_throw_missed.rs) leaves no
/// start, and one from a start is lowered again as any other: the start says nothing of it.
#[test]
fn a_build_whose_first_pass_missed_an_error_gives_the_same_program() {
    let (right, ..) = build(THROWS, None);
    let ((first, left, _), missed) = ignoring_errors_of("over", || build(THROWS, None));
    assert!(missed > 0 && first == right);
    let ((second, again, passes), missed) =
        ignoring_errors_of("over", || build(THROWS, Some(&left)));
    assert!(missed > 0 && second == right);
    assert_eq!(again, left);
    assert_eq!(passes, missed + 1);
}

/// `P` is counted in the first version, which links two of them. In the second one nothing
/// shares one, but the glue that its counting brings does, so its count is its own reason.
const LINKED: &str = "interface I { next(): I | null; id: number }
class P implements I { id = 1; q: I | null = null; next(): I | null { return this.q; } }
function main() {
  const p = new P();
  const r = new P();
  p.q = r; r.q = p; console.log(p.next()?.next()?.id);
}
";
pub(super) const UNLINKED: &str = "interface I { next(): I | null; id: number }
class P implements I { id = 1; q: I | null = null; next(): I | null { return this.q; } }
function main() {
  const p = new P();
  const r = new P();
  console.log(p.next() === null, r.id);
}
";

/// After an edit a build counts what the program needs, and may count more: what an earlier version
/// needed. It is one pass when the edit shares nothing new.
#[test]
fn a_build_after_an_edit_counts_no_less_than_a_first_build() {
    // From, to, and whether the edit shares something new.
    let edits = [
        (V1, V3, false),
        (LINKED, UNLINKED, false),
        (V3_FN_COMPARED, V3, false),
        (PROXIED, UNPROXIED, true),
        (UNPROXIED, PROXIED, true),
        (LOCKED, V3, true),
        (MAPPED, V3, false),
        (V3, V1, true),
        (V1, SHAPED, true),
        (WEAKREF_V1, V1, true),
        (WALK_V1, WALK_V2, true),
        (V3, CELLS, true),
        (CELLS, V3, false),
    ];
    // Std's code for a target may note a use of its own: on Windows C calls into its threads.
    for target in [None, Some("x86_64-pc-windows-msvc")] {
        for (from, to, more) in edits {
            let (_, left, _) = build_for(from, None, target);
            let (cold, needs, first) = build_for(to, None, target);
            let (warm, kept, passes) = build_for(to, Some(&left), target);
            // The environments that trace glue walks are found again without the last weak map: a pass.
            let unmapped = usize::from(from == MAPPED);
            // So is that no collection runs code, without the last cycle: each pass asks that anew.
            let uncollected = usize::from(from == CELLS);
            let most = if more { first } else { 1 } + unmapped + uncollected;
            let edit = format!("{target:?} after\n{from}\nfor\n{to}");
            assert!(passes <= most, "{passes} passes, {edit}");
            assert!(functions(&cold).len() > 100, "no functions in\n{cold}");
            let lost: Vec<_> = (functions(&cold).difference(&functions(&warm)).copied()).collect();
            assert!(lost.is_empty(), "{lost:?}, {edit}");
            // One that has left a part of std leaves no start, so that the next is a first build.
            if CountedSeed::from_text(&kept).is_none_or(|kept| kept.is_empty()) {
                continue;
            }
            let names = |text: &str| -> BTreeSet<String> {
                let named = text.lines().filter(|l| l.starts_with(' '));
                named.map(str::to_string).collect()
            };
            let lost: Vec<_> = names(&needs).difference(&names(&kept)).cloned().collect();
            assert!(lost.is_empty(), "{lost:?}, {edit}");
        }
    }
}

/// A cycle that only a captured variable holds, there from an edit on: the builds after it start from
/// the classes such variables hold, which the edited build left, and give the program a first build
/// gives.
#[test]
fn a_cycle_held_by_a_variable_is_kept_from_build_to_build() {
    let (first, _, _) = build(CELLS, None);
    let (_, before, _) = build(V3, None);
    let (edited, mut left, _) = build(CELLS, Some(&before));
    assert_eq!(functions(&edited), functions(&first));
    for _ in 0..2 {
        assert!(left.contains("\nH\n adt A\n"), "{left}");
        let (again, kept, passes) = build(CELLS, Some(&left));
        assert_eq!((&again, passes), (&edited, 1));
        left = kept;
    }
}

/// An object that nothing holds but the variable its own closure captured.
pub(super) const CELLS: &str =
    "class A { constructor(public f: () => number, public n: number) {} }
function one(i: number): number {
  const a = new A(() => a.n, i);
  return a.f();
}
function main() {
  let s = 0;
  for (let i = 0; i < 3; i++) { s += one(i); }
  console.log(s);
}
";

/// The names of the functions of `program`.
pub(super) fn functions(program: &str) -> BTreeSet<&str> {
    let named = program.lines().filter(|l| l.starts_with("fn#"));
    (named.filter_map(|l| l.split_once('(')?.0.rsplit(' ').next())).collect()
}

/// A lock whose value a weak or proxy fact makes exclusive is so in a build after an edit only
/// where a first build says so: a reader that waited for another could wait for ever.
#[test]
fn a_build_after_an_edit_never_makes_a_read_exclusive() {
    for (from, to) in [(WEAK_V1, WEAK_V2), (WALK_V1, WALK_V2)] {
        let (_, left, _) = build(from, None);
        // As `from` would leave it if its own lock weren't one.
        let seed = lower(from, None).1.to_text();
        let (cold, _, _) = build(to, None);
        for left in [left, seed] {
            let (warm, _, _) = build(to, Some(&left));
            assert_eq!(writes(&warm), writes(&cold), "{to}");
            assert_eq!(reads(&warm), reads(&cold), "{to}");
        }
    }
}

/// A lock that says nothing of a program's weak references and proxies keeps no program from
/// starting: its value has none of them.
pub(super) const LOCKED: &str = "class Settings { n: number = 1; }
class Item { name: string = \"a\"; }
function main() {
  const lock = new RwLock(new Settings());
  lock.read((s) => console.log(s.n));
  const item = new Item();
  const weak = new WeakRef(item);
  const state = new Proxy({ count: 0 }, { set(t, k, v) { (t as any)[k] = v; return true; } });
  state.count = 2;
  console.log(state.count, weak.deref() !== undefined);
}
";

/// A weak map, whose trace glue looks into closures' environments and generators' frames; and a lock
/// whose value has a function, so that its read is exclusive by its shape.
pub(super) const MAPPED: &str = "class Item { name: string = \"a\"; }
class Handler { run: () => number = () => 1; }
function* names(item: Item): Generator<string> { yield item.name; yield \"end\"; }
function main() {
  const item = new Item();
  const seen = new WeakMap<Item, () => string>();
  seen.set(item, () => item.name);
  console.log(seen.get(item)?.() ?? \"none\", [...names(item)].length);
  const lock = new RwLock(new Handler());
  lock.read((h) => console.log(h.run()));
}
";

/// A flag of it is found in a first build's first pass, and nothing asks for it in the last.
const FOUND_EARLY: &str = include_str!("../../../../tests/golden/lang/any_view_channel.velt");

/// Shared arrays of types that only lowering makes: maps, functions, promises, object types and
/// unions at the type a generic function is called with.
pub(super) const MADE: &str = "class Holder<T> { items: T[]; constructor(items: T[]) { this.items = items; } }
function count<T>(x: T): number {
  const maps: Map<string, T>[] = [];
  const m = new Holder(maps);
  maps.push(new Map<string, T>());
  m.items[0].set(\"a\", x);
  const fns: ((x: T) => T)[] = [];
  const f = new Holder(fns);
  fns.push((y: T) => y);
  const pairs: { key: string; value: T }[] = [];
  const p = new Holder(pairs);
  pairs.push({ key: \"k\", value: x });
  const waits: Promise<T>[] = [];
  const w = new Holder(waits);
  waits.push(Promise.resolve(x));
  const either: (T | Error)[] = [];
  const e = new Holder(either);
  either.push(x);
  return m.items.length + f.items.length + p.items.length + w.items.length + e.items.length + maps[0].size;
}
class Point { x = 1; }
function main() {
  console.log(count(new Point()), count(4), count(\"s\"));
}
";

/// `Mod<any>` is written as the object type `{ default: any }` that the program writes too, and lowering
/// takes the one it meets first for both: a build from the last one's types meets the same one.
const SPELLED_ALIKE: &str = "interface Mod<T> { default: T; }
function pick<T>(mod: T | Mod<T>, isMod: boolean): T {
  return isMod ? (mod as Mod<T>).default : (mod as T);
}
function main() {
  const m: any = { default: 1 };
  const u: unknown = { default: 2 };
  console.log(pick<any>(m, true), pick<unknown>(u, true));
}
";

/// The same for unions of generic object types.
const SPELLED_ALIKE_UNIONS: &str = "type Ok<T> = { tag: \"ok\"; value: T };
type Err<E> = { tag: \"err\"; error: E };
type Res<T, E> = Ok<T> | Err<E>;
function get<T, E>(r: Res<T, E>): T | null { return r.tag === \"ok\" ? r.value : null; }
function keep<T>(v: T): T[] { const all = [v]; const same = all; same.push(v); return all; }
function main() {
  const a: { tag: \"ok\"; value: any } | { tag: \"err\"; error: unknown } = { tag: \"ok\", value: 1 };
  const b: any = 3;
  const c: Res<any, unknown> = b === 3 ? { tag: \"ok\", value: b } : { tag: \"err\", error: b };
  console.log(get<any, unknown>(a), get(c), keep(a).length, keep(c).length);
}
";

/// [`PROXIED`] without its only proxy.
pub(super) const UNPROXIED: &str = "function main() {
  const seen: string[] = [];
  const state = { a: { b: 1 } };
  console.log(state.a.b, seen.length);
}
";

/// A program that makes a proxy.
pub(super) const PROXIED: &str = "function main() {
  const seen: string[] = [];
  const state = new Proxy({ a: { b: 1 } }, {
    get(t, k) { seen.push(String(k)); return (t as any)[k]; },
  });
  console.log(state.a.b, seen.length);
}
";

/// A damaged entry of the build cache is no seed.
#[test]
fn a_cut_off_seed_is_none() {
    let (_, left, _) = build(V1, None);
    assert!(CountedSeed::from_text(&left).is_some());
    assert_eq!(CountedSeed::from_text(&left[..left.len() / 2]), None);
    assert_eq!(CountedSeed::from_text("n\u{f6}t a seed"), None);
    assert_eq!(CountedSeed::from_text(""), None);
}
