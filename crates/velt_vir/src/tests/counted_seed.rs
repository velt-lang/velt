//! The counted types carried from one lowering to the next (lower/boxing/seed.rs, `velt dev`):
//! a seed naming exactly the types a program counts makes its lowering one pass, with the same
//! program as without it, also for another version of the program with another type table.

use crate::lower::PASSES;
use crate::{lower_seeded, CountedSeed, LowerOptions};

use super::std_src::check_src;

mod cells;
mod envs;
mod starts;

/// Objects shared through a closure and a second binding: their classes are counted, which a
/// lowering without a seed finds in its first pass and builds again in a second one.
pub(super) const V1: &str = "class Node { v: number = 0; next: Node | null = null; }
function main() {
  const a = new Node();
  const b = a;
  const bump = () => { b.v += 1; };
  bump();
  a.next = new Node();
  console.log(a.v, b.v);
}
";

/// [`V1`] after an edit: a new function in front of `main` and a changed string, so the
/// definitions and the type table are another program's.
const V2: &str = "class Node { v: number = 0; next: Node | null = null; }
function twice(n: number): number { return n * 2; }
function main() {
  const a = new Node();
  const b = a;
  const bump = () => { b.v += 1; };
  bump();
  a.next = new Node();
  console.log(\"edited\", twice(a.v), b.v);
}
";

/// The program (as text), its seed, and the passes its lowering took.
pub(super) fn lower(src: &str, seed: Option<&CountedSeed>) -> (String, CountedSeed, usize) {
    let hir = check_src(src);
    let opts = LowerOptions {
        counted_seed: seed,
        ..Default::default()
    };
    let before = PASSES.with(|n| n.get());
    let (program, seed) = lower_seeded(&hir, &opts).expect("lowered");
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let passes = PASSES.with(|n| n.get()) - before;
    (program.to_string(), seed, passes)
}

#[test]
fn a_seed_of_the_same_program_lowers_it_once_and_the_same() {
    let (cold, seed, cold_passes) = lower(V1, None);
    assert_ne!(seed, CountedSeed::default(), "the program counts types");
    assert!(
        cold_passes >= 2,
        "without a seed, a pass finds the counted types"
    );
    let (warm, again, warm_passes) = lower(V1, Some(&seed));
    assert_eq!(warm_passes, 1, "the seed's types are the program's");
    assert_eq!(again, seed);
    assert!(warm == cold, "the same program with and without the seed");
}

#[test]
fn a_seed_carries_over_to_an_edited_version() {
    let (_, seed, _) = lower(V1, None);
    let (cold, cold_seed, _) = lower(V2, None);
    let (warm, warm_seed, warm_passes) = lower(V2, Some(&seed));
    assert_eq!(warm_passes, 1, "the edit counts the same types");
    assert_eq!(warm_seed, cold_seed);
    assert!(
        warm == cold,
        "the same program with and without the old version's seed"
    );
}

/// An array literal beside the array type it is given to: the checker makes a twin of `string[]`
/// (`TyTable::twin`), which has the same name in a seed.
pub(super) const TWIN: &str = "function firsts(xs: string[]): string[] { return [xs[0]]; }
function main() {
  const a: string[] = [\"a\"];
  const b = a;
  const grow = () => { b.push(\"b\"); };
  grow();
  console.log(a.length, firsts(a).length);
}
";

/// A seed's name counts the type itself, not its twin, which the first pass would find again.
#[test]
fn a_seed_names_a_type_and_not_its_twin() {
    let (cold, seed, _) = lower(TWIN, None);
    let (warm, again, warm_passes) = lower(TWIN, Some(&seed));
    assert_eq!(warm_passes, 1, "the seed's types are the program's");
    assert_eq!(again, seed);
    assert!(warm == cold, "the same program with and without the seed");
}

/// A `new` whose collection may run code of the program: a function holds what it read before it.
pub(super) const COLLECTED: &str =
    include_str!("../../../../tests/golden/lang/new_may_collect.velt");

/// A seed says which classes the collector tracks and whether a collection may run code: one
/// pass, and the functions hold those values.
#[test]
fn a_seeded_program_holds_what_it_read_before_a_collection() {
    let (cold, seed, _) = lower(COLLECTED, None);
    let (warm, again, passes) = lower(COLLECTED, Some(&seed));
    assert_eq!(passes, 1, "the seed says all the program needs");
    assert_eq!(again, seed);
    assert!(warm == cold, "the same program with and without the seed");
}

/// [`V1`] after an edit that stops sharing `Node`: one binding, no closure.
pub(super) const V3_PLAIN: &str = "class Node { v: number = 0; next: Node | null = null; }
function main() {
  const a = new Node();
  a.v += 1;
  console.log(a.v);
}
";

/// [`V3_PLAIN`] with a function value: `main` calls one in every version compared here, which may
/// throw, and its signature says so.
const V3: &str = "class Node { v: number = 0; next: Node | null = null; }
function hello(): void { console.log(\"hello\"); }
function main() {
  const a = new Node();
  const say: () => void = hello;
  say();
  a.v += 1;
  console.log(a.v);
}
";

/// A seed naming a type the edited version no longer needs (the case of a `velt dev` reload
/// that removes a share): it stays counted, in one pass, and the program is valid.
#[test]
fn a_stale_seed_keeps_its_types_counted_in_one_pass() {
    let (_, seed, _) = lower(V1, None);
    assert!(seed.names("adt Node"), "v1 counts Node: {seed:?}");
    let (_, cold_seed, _) = lower(V3, None);
    assert!(
        !cold_seed.names("adt Node"),
        "v3 alone counts nothing of Node"
    );
    // `lower` verifies the program.
    let (_, warm_seed, warm_passes) = lower(V3, Some(&seed));
    assert_eq!(warm_passes, 1, "nothing more to find");
    assert!(
        warm_seed.names("adt Node"),
        "the stale seed keeps Node counted"
    );
}

/// An `RwLock` of a class a `WeakRef` points at: its `read` is exclusive (a weak-capable object
/// cannot be read beside others), a write lock.
pub(super) const WEAK_V1: &str = "class Config { n: number = 1; }
function main() {
  const c = new Config();
  const w = new WeakRef(c);
  const lk = new RwLock(c);
  lk.read((x) => console.log(x.n));
  console.log(w.deref() !== undefined);
}
";

/// [`WEAK_V1`] after an edit that drops the `WeakRef`: `read` is shared again.
pub(super) const WEAK_V2: &str = "class Config { n: number = 1; }
function main() {
  const c = new Config();
  const lk = new RwLock(c);
  lk.read((x) => console.log(x.n));
}
";

/// Does the VIR text `v` take an `RwLock` exclusively: std's write or its read where readers take
/// turns (rw_write.velt), as the module or its prebuilt entry point?
pub(super) fn writes(v: &str) -> bool {
    let calls = [
        "rwWrite",
        "rwReadAlone",
        "velt_hook_rw_write",
        "velt_hook_rw_read_alone",
        "rwReadInTurn",
        "velt_hook_rw_read_in_turn",
    ];
    calls.iter().any(|c| v.contains(c))
}

/// Does the VIR text `v` take an `RwLock` beside other readers (std's `rwRead`)?
pub(super) fn reads(v: &str) -> bool {
    let v = v
        .replace("rwReadAlone", "")
        .replace("velt_hook_rw_read_alone", "")
        .replace("rwReadInTurn", "")
        .replace("velt_hook_rw_read_in_turn", "");
    v.contains("rwRead") || v.contains("velt_hook_rw_read")
}

/// What decides an exclusive `read` is never seeded (lower/boxing/seed.rs): the old version's
/// weak class must not make the edited version's reads exclusive (readers waiting for each
/// other would deadlock where the cold build lets them both read).
#[test]
fn a_stale_seed_never_makes_a_read_exclusive() {
    let (v1, seed, _) = lower(WEAK_V1, None);
    assert!(writes(&v1), "v1 reads exclusively");
    let (cold, _, _) = lower(WEAK_V2, None);
    assert!(reads(&cold) && !writes(&cold));
    let (warm, _, _) = lower(WEAK_V2, Some(&seed));
    assert!(
        reads(&warm) && !writes(&warm),
        "v2 with v1's seed reads beside others, as cold"
    );
}

/// A `Config` shared through a second binding (counted), a `WeakMap` whose key is a `Holder` of a
/// `Config`, and an `RwLock` of a `Config`: the weak walk from `Holder` reaches the counted
/// `Config`, which becomes weak-capable, so the lock's `read` is exclusive.
pub(super) const WALK_V1: &str = "class Config { n: number = 1; }
class Holder { cfg: Config = new Config(); }
function main() {
  const a = new Config();
  const b = a;
  b.n = 2;
  console.log(a.n);
  const h = new Holder();
  const w = new WeakMap<Holder, number>();
  w.set(h, 1);
  const lk = new RwLock(new Config());
  lk.read((x) => console.log(x.n));
  console.log(w.has(h));
}
";

/// [`WALK_V1`] after an edit that stops sharing `Config`: not counted, the weak walk stops at
/// it, and `read` is shared.
pub(super) const WALK_V2: &str = "class Config { n: number = 1; }
class Holder { cfg: Config = new Config(); }
function main() {
  const a = new Config();
  a.n = 2;
  console.log(a.n);
  const h = new Holder();
  const w = new WeakMap<Holder, number>();
  w.set(h, 1);
  const lk = new RwLock(new Config());
  lk.read((x) => console.log(x.n));
  console.log(w.has(h));
}
";

/// A seeded counted class reached by the weak walk would make a read exclusive: a program with a
/// lock and a weak or proxy fact is lowered again without the seed (`locks_may_follow_seed`).
#[test]
fn a_seeded_class_the_weak_walk_reaches_never_makes_a_read_exclusive() {
    let (v1, seed, _) = lower(WALK_V1, None);
    assert!(writes(&v1), "v1 reads exclusively");
    assert!(seed.names("adt Config"), "v1 counts Config");
    let (cold, cold_seed, _) = lower(WALK_V2, None);
    assert!(reads(&cold) && !writes(&cold));
    let (warm, warm_seed, _) = lower(WALK_V2, Some(&seed));
    assert!(warm == cold, "v2 with v1's seed is lowered as without it");
    assert_eq!(warm_seed, cold_seed);
}

/// Nothing is followed from the target of a `WeakRef`: a lock of a class that it leads to is read
/// beside others.
#[test]
fn a_class_a_weak_refs_target_leads_to_is_read_beside_others() {
    let src = WALK_V1
        .replace("new WeakMap<Holder, number>()", "new WeakRef(h)")
        .replace("  w.set(h, 1);\n", "")
        .replace("w.has(h)", "w.deref() !== undefined");
    let (v, seed, _) = lower(&src, None);
    assert!(seed.names("adt Config"), "Config is counted");
    assert!(reads(&v) && !writes(&v));
}

/// What the dev host restarts for instead of swapping (#2653): `next` lowered from `prev`'s seed,
/// compared with it.
fn change(prev: &str, next: &str) -> Option<String> {
    let (_, seed, _) = lower(prev, None);
    let (_, next_seed, _) = lower(next, Some(&seed));
    seed.representation_change(&next_seed)
}

#[test]
fn a_class_that_starts_being_counted_is_a_representation_change() {
    assert_eq!(change(V3, V1).as_deref(), Some("class Node is now counted"));
}

#[test]
fn an_edit_that_keeps_the_counted_types_is_no_representation_change() {
    assert_eq!(change(V1, V2), None);
    // The seed keeps `Node` counted (`a_stale_seed_keeps_its_types_counted_in_one_pass`).
    assert_eq!(change(V1, V3), None);
}

/// [`V3`] with a new class that is counted from the start: no live object has it yet.
const V3_NEW_CLASS: &str = "class Node { v: number = 0; next: Node | null = null; }
class Leaf { v: number = 0; }
function main() {
  const a = new Node();
  a.v += 1;
  const l = new Leaf();
  const m = l;
  const bump = () => { m.v += 1; };
  bump();
  console.log(a.v, l.v);
}
";

#[test]
fn a_new_counted_class_is_no_representation_change() {
    let (_, seed, _) = lower(V3_NEW_CLASS, None);
    assert!(seed.names("adt Leaf"), "Leaf is counted: {seed:?}");
    assert_eq!(change(V3, V3_NEW_CLASS), None);
}

/// A write through a cast adds a key to a class's instances, or to an object type's or an
/// interface's, which have one more field for it from then on (extra_keys.rs, #7208): those the
/// running version made don't.
#[test]
fn a_type_whose_objects_start_keeping_added_keys_is_a_representation_change() {
    let program = |write: &str| {
        format!(
            "class P {{ v: number = 1; }}
interface I {{ v: number }}
class Q {{ v: number = 1; }}
function main() {{
  const p = new P();
  const i: I = {{ v: 1 }};
  const o = {{ w: 1 }};
  const q = new Q();
  (q as unknown as {{ t?: number }}).t = 1;
  // Shared: counted in every version.
  const p2 = p;
  const i2 = i;
  const o2 = o;
  const bump = () => {{ p2.v += 1; i2.v += 1; o2.w += 1; }};
  bump();
  {write}
  console.log(p.v, i.v, o.w, q.v);
}}
"
        )
    };
    let plain = program("");
    for name in ["p", "i", "o"] {
        let after = program(&format!("({name} as unknown as {{ t?: number }}).t = 2;"));
        let why = change(&plain, &after).unwrap_or_default();
        assert!(
            why.ends_with("given properties it doesn't declare"),
            "{name}: {why:?}"
        );
        assert!(change(&after, &plain).is_some(), "{name}: the other way");
        // An edit of code alone. (Without the call `main`, which hands on what a refused write in it
        // throws, would have another signature.)
        let edited = after.replace("o2.w += 1;", "o2.w += 2;");
        assert_ne!(edited, after);
        assert_eq!(change(&after, &edited), None);
    }
}

/// A lowering done again without the seed (`locks_may_follow_seed`) stops counting `Config`.
#[test]
fn a_class_that_stops_being_counted_is_a_representation_change() {
    assert_eq!(
        change(WALK_V1, WALK_V2).as_deref(),
        Some("class Config is no longer counted")
    );
}

/// [`V3`] after an edit that compares function values: every closure gets an identity.
pub(super) const V3_FN_COMPARED: &str = "class Node { v: number = 0; next: Node | null = null; }
function main() {
  const a = new Node();
  a.v += 1;
  const f = () => 1;
  const g = () => 1;
  console.log(a.v, f === g);
}
";

#[test]
fn closures_that_get_an_identity_are_a_representation_change() {
    assert_eq!(
        change(V3, V3_FN_COMPARED).as_deref(),
        Some("the identity of function values changed")
    );
}

/// A `Config` a `WeakRef` points at: counted and weak-capable.
pub(super) const WEAKREF_V1: &str = "class Config { n: number = 1; }
function main() {
  const c = new Config();
  const w = new WeakRef(c);
  console.log(c.n, w.deref() !== undefined);
}
";

/// [`WEAKREF_V1`] after an edit that drops the `WeakRef`: `Config` stays counted (the seed), but
/// is no longer weak-capable, as nothing loads what releases weak objects.
const WEAKREF_V2: &str = "class Config { n: number = 1; }
function main() {
  const c = new Config();
  console.log(c.n);
}
";

/// Live objects carry the flag, and with the `WeakRef` the edit drops the hook that releases them:
/// `Config` can't stay weak-capable.
#[test]
fn a_class_that_stops_being_weak_capable_is_a_representation_change() {
    let reason = change(WEAKREF_V1, WEAKREF_V2).expect("a change");
    assert!(reason.starts_with("class Config is no longer"), "{reason}");
}

/// [`WEAKREF_V1`] after an edit that makes the `WeakRef` one of another class.
const WEAKREF_OTHER: &str = "class Config { n: number = 1; }
class Other { n: number = 2; }
function main() {
  const c = new Config();
  const w = new WeakRef(new Other());
  console.log(c.n, w.deref() !== undefined);
}
";

/// A class stays weak-capable where only an earlier version held it weakly, as its live objects are;
/// one held weakly now that was not before is a change.
#[test]
fn a_class_held_weakly_before_stays_weak_capable() {
    let reason = change(WEAKREF_V1, WEAKREF_OTHER);
    assert_eq!(reason, None, "`Other` is new");
    let both = "class Config { n: number = 1; }
class Other { n: number = 2; }
function main() {
  const c = new Config(); const o = new Other(); const kept = o;
  const bump = () => { kept.n += 1; };
  bump();
  const w = new WeakRef(c);
  console.log(c.n, o.n, w.deref() !== undefined);
}
";
    let reason = change(both, WEAKREF_OTHER).expect("`Other` is newly held weakly");
    assert!(reason.ends_with("is now weak-capable"), "{reason}");
}

/// A program whose values of `Holder`, in `Outer` and as they are, live as long as `kept`.
const TYPES: &str = "class Text { words: string[] = []; }
class Count { n: number = 7; }
enum Mood { Good, Bad }
interface Shape { area(): number; name(): string; }
class Square implements Shape { area(): number { return 1; } name(): string { return \"sq\"; } }
class Holder {
  part: Count = new Count();
  text: Text = new Text();
  list: number[] = [1];
  x: number = 1;
  y: number = 2;
  mood: Mood = Mood.Bad;
}
type Outer = { inner: Holder };
let kept: Outer[] = [];
function show(h: Holder, n: number): string { return `${h.x} ${n}`; }
function main() {
  kept = [{ inner: new Holder() }];
  const s: Shape = new Square();
  const seen = kept[0].inner;
  const log = () => { console.log(seen.x); };
  log();
  console.log(show(seen, seen.y), s.area(), s.name(), seen.mood === Mood.Good, seen.text.words.length, seen.list.length);
}
";

/// What is asked of a type is its fields, not its layout: an object is a pointer whatever its
/// class, so none of these edits changes a layout (#5220).
#[test]
fn an_edit_of_a_type_is_a_representation_change() {
    for (from, to, reason) in [
        (
            "part: Count = new Count();\n  text: Text = new Text();",
            "part: Text = new Text();\n  text: Text = new Text();",
            "the type of Holder.part changed",
        ),
        (
            "list: number[] = [1];",
            "list: string[] = [];",
            "the type of Holder.list changed",
        ),
        (
            "x: number = 1;\n  y: number = 2;",
            "y: number = 2;\n  x: number = 1;",
            "the fields of Holder changed",
        ),
        (
            "part: Count = new Count();",
            "part: Count = new Count();\n  more: number = 0;",
            "Holder gained a field",
        ),
        (
            "Good, Bad",
            "Bad, Good",
            "the members of Mood changed",
        ),
        (
            "area(): number; name(): string;",
            "name(): string; area(): number;",
            "the members of Shape changed",
        ),
        (
            "h: Holder, n: number): string",
            "h: Holder, n: number | string): string",
            "the signature of show changed",
        ),
        (
            "type Outer = { inner: Holder };",
            "type Outer = { inner: Holder; more?: number };",
            "the type of a module state slot changed",
        ),
        (
            "const seen = kept[0].inner;",
            "const seen = { x: 1, y: 2, mood: Mood.Bad, part: new Count(), text: new Text(), list: [1] };",
            "the captures of main::{closure#0} changed",
        ),
    ] {
        let next = TYPES.replacen(from, to, 1);
        assert_ne!(next, TYPES, "{from}");
        let next = match reason.contains("captures") {
            true => next.replacen("show(seen, seen.y)", "show(new Holder(), 2)", 1),
            false => next,
        };
        assert_eq!(change(TYPES, &next).as_deref(), Some(reason), "{to}");
    }
}

#[test]
fn an_edit_of_code_is_no_representation_change() {
    for (from, to) in [
        ("n: number = 7;", "n: number = 8;"),
        (
            "class Count {",
            "class New { z: number = 1; }\nclass Count {",
        ),
        (
            "n: number = 7;",
            "n: number = 7; twice(): number { return this.n * 2; }",
        ),
        ("return `${h.x} ${n}`;", "return `${h.x + 1} ${n}`;"),
        (
            "function main() {",
            "function more(): number { return 1; }\nfunction main() {",
        ),
    ] {
        let next = TYPES.replacen(from, to, 1);
        assert_ne!(next, TYPES, "{from}");
        assert_eq!(change(TYPES, &next), None, "{to}");
    }
}

/// State held through proxies: the types a `get` trap's answer may be are found a pass at a
/// time, from the proxied object to the ones its fields hold.
const PROXY_V1: &str = "type Leaf = { n: number };
type Inner = { leaf: Leaf; name: string };
type State = { inner: Inner; count: number };
function wrap<T extends object>(t: T): T {
  return new Proxy(t, {
    get(o, k, r) {
      const v: any = Reflect.get(o, k, r);
      return typeof v === \"object\" && v !== null ? wrap(v) : v;
    },
  });
}
function main() {
  const s: State = wrap<State>({ inner: { leaf: { n: 1 }, name: \"a\" }, count: 0 });
  s.inner.leaf.n += 1;
  s.count += 1;
  console.log(s.inner.leaf.n, s.count, s.inner.name);
}
";

/// The next version starts from the proxy types too: one pass, and the program a lowering
/// without the seed gives.
#[test]
fn a_seed_carries_the_types_that_may_hold_a_proxy() {
    let (cold, seed, cold_passes) = lower(PROXY_V1, None);
    assert!(cold_passes >= 3, "found a pass at a time: {cold_passes}");
    let (warm, again, warm_passes) = lower(PROXY_V1, Some(&seed));
    assert_eq!(warm_passes, 1, "the seed's types are the program's");
    assert_eq!(seed.representation_change(&again), None);
    // But for the names of types only an earlier pass asked for (any_same_fn.rs), which count nothing.
    let counted = |mut s: CountedSeed| {
        s.known.clear();
        s
    };
    assert_eq!(counted(again), counted(seed.clone()));
    assert!(warm == cold, "the same program with and without the seed");
    let v2 = PROXY_V1.replace("s.count += 1;", "s.count += 2;");
    let (cold, _, _) = lower(&v2, None);
    let (warm, _, warm_passes) = lower(&v2, Some(&seed));
    assert_eq!(warm_passes, 1, "the edit proxies the same types");
    assert!(warm == cold, "the edited program with and without the seed");
}

/// A version that makes no proxy any more is lowered as without the seed: that a program makes
/// proxies decides more than how its values are held.
#[test]
fn a_version_without_proxies_forgets_the_ones_before_it() {
    let (_, seed, _) = lower(PROXY_V1, None);
    let v2 = PROXY_V1.replace("wrap<State>(", "(");
    let (cold, cold_seed, _) = lower(&v2, None);
    let (warm, warm_seed, _) = lower(&v2, Some(&seed));
    assert!(warm == cold, "as without the seed");
    assert_eq!(warm_seed, cold_seed);
}

/// Whether an `RwLock`'s `read` is exclusive follows from what may hold a proxy: the version that
/// adds a lock is lowered as without the seed, and so is the one after it.
#[test]
fn a_version_with_a_lock_finds_its_proxy_types_itself() {
    let (_, seed, _) = lower(PROXY_V1, None);
    let v2 = PROXY_V1.replace(
        "function main() {",
        "class Config { n: number = 1; }
function main() {
  const lk = new RwLock(new Config());
  lk.read((x) => console.log(x.n));",
    );
    let (cold, cold_seed, _) = lower(&v2, None);
    for from in [&seed, &cold_seed] {
        let (warm, warm_seed, _) = lower(&v2, Some(from));
        assert!(warm == cold, "as without the seed");
        assert_eq!(&warm_seed, &cold_seed);
    }
}

/// One shape written out and made by a generic class: types spelled alike, of which lowering
/// uses one.
const ALIKE: &str = "type Box<T> = { value: T };
type Sort = { key: string; up: boolean };
class Cell<T> {
  box: Box<T>;
  constructor(v: T) { this.box = { value: v }; }
  get(): Box<T> { return this.box; }
}
function main() {
  const c = new Cell<Sort | null>(null);
  const b: { value: Sort | null } = c.get();
  const d: Box<Sort | null> = b;
  const set = () => { b.value = { key: \"k\", up: true }; };
  set();
  console.log(d.value?.key, c.box.value?.up);
}
";

/// A name in a seed is the type lowering uses of those spelled alike.
#[test]
fn a_seed_names_the_type_lowering_uses_of_a_shape() {
    let (cold, seed, cold_passes) = lower(ALIKE, None);
    assert!(cold_passes >= 2, "the shape is found to be counted");
    let (warm, again, warm_passes) = lower(ALIKE, Some(&seed));
    assert_eq!(warm_passes, 1, "the seed's types are the program's");
    assert_eq!(again, seed);
    assert!(warm == cold, "the same program with and without the seed");
}

/// Std gives up a regular expression's tables as `Held<DfaTables>`, an instance of a generic
/// class that only lowering makes: the checked program's types lack it.
const MADE: &str = "function main() {
  const re = /(a|b)+c/g;
  console.log(\"aabc\".replace(re, \"x\"), re.test(\"abc\"));
}
";

#[test]
fn a_seed_makes_the_instances_the_type_table_lacks() {
    let (cold, seed, cold_passes) = lower(MADE, None);
    assert!(cold_passes >= 2, "the instances are found: {cold_passes}");
    let (warm, again, warm_passes) = lower(MADE, Some(&seed));
    assert_eq!(warm_passes, 1, "the seed's types are the program's");
    assert_eq!(again, seed);
    assert!(warm == cold, "the same program with and without the seed");
}

/// An `await` whose steps nothing observes, which only a whole lowering tells.
const STEPS: &str = "async function one(n: number): Promise<number> { await null; return n; }
async function main() {
  console.log(await one(1));
}
";

/// The seed says that nothing observes them, and a version that does gets them back.
#[test]
fn a_seed_carries_that_nothing_observes_the_await_steps() {
    let (_, seed, _) = lower(STEPS, None);
    let (warm, again, warm_passes) = lower(STEPS, Some(&seed));
    assert_eq!((warm_passes, &again), (1, &seed));
    assert!(warm == lower(STEPS, None).0);
    let v2 = STEPS.replace(
        "async function main() {",
        "async function step(s: string): Promise<void> { await null; console.log(s); }
async function main() {
  await Promise.all([step(\"a\"), step(\"b\")]);
  Promise.resolve(1).then(() => console.log(\"then\"));
  await null;",
    );
    let (cold, cold_seed, _) = lower(&v2, None);
    assert_ne!(cold_seed.no_await_steps, seed.no_await_steps);
    let (warm, warm_seed, _) = lower(&v2, Some(&seed));
    assert!(warm == cold, "the same program with and without the seed");
    assert_eq!(warm_seed, cold_seed);
}

/// A version lowered as without the seed may proxy fewer types than the running one: a value the
/// running one made a proxy would not fit it.
#[test]
fn a_version_that_stops_proxying_is_a_representation_change() {
    let v2 = PROXY_V1.replace("wrap<State>(", "(");
    assert!(change(PROXY_V1, &v2).is_some());
    // One that proxies something else keeps the types carried over. (Each holds an error as an `any`: the
    // first pass over a seed takes a conversion to throw, and so to hand one on, before it knows better.)
    let failed =
        "const failed: any = new Error(\"x\");\n  console.log(failed.message);\n  console.log(";
    let v1 = PROXY_V1.replace("console.log(", failed);
    let v2 = v2.replace("console.log(", &format!("wrap({{ a: 1 }});\n  {failed}"));
    assert_eq!(change(&v1, &v2), None);
}

/// Classes held through a proxy: only the reads of their fields lead from one to the next.
const PROXY_CLASSES: &str = "class Leaf { n: number = 1; }
class Inner { leaf: Leaf = new Leaf(); }
class State { inner: Inner = new Inner(); }
function main() {
  const p: any = new Proxy(new State(), {});
  const s = p as State;
  const i = s.inner;
  const l = i.leaf;
  l.n += 1;
  console.log(s.inner.leaf.n);
}
";

/// The first pass of a build finds all of them, though it doesn't know yet that the program
/// makes proxies.
#[test]
fn the_first_pass_finds_the_types_the_fields_of_a_proxy_hold() {
    let (_, seed, passes) = lower(PROXY_CLASSES, None);
    for class in ["Leaf", "Inner", "State"] {
        assert!(seed.names(&format!("adt {class}")), "{class} is counted");
    }
    // One more where only the second pass wrote down what is read; the rest find std's own.
    assert!(passes <= 4, "{passes} passes");
}

/// A list whose nodes hold a dynamic value: a number.
const HELD_NUMBER: &str =
    "class Node { v: number = 0; next: Node | null = null; held: any = null; }
function main() {
  const a = new Node();
  const b = a;
  const other: any = new Node();
  a.next = b;
  a.held = 1;
  console.log(a.v, b.v, other.v);
}
";

/// Where a cycle comes to go through a dynamic value, collections look into them, and read a word of
/// the `any` tables that the values made before don't have: no swap. The version after it starts
/// from what this one found.
#[test]
fn a_cycle_through_an_any_changes_the_tables_and_is_seeded() {
    let plain = HELD_NUMBER.replace("const other: any = new Node();", "const other: any = 2;");
    let plain = plain.replace("other.v", "other");
    let (_, seed, _) = lower(HELD_NUMBER, None);
    let (_, plain_seed, _) = lower(&plain, None);
    assert_eq!(
        plain_seed.representation_change(&seed).as_deref(),
        Some("the `any` tables' trace slot changed")
    );
    let (cold, _, _) = lower(HELD_NUMBER, None);
    let (warm, again, passes) = lower(HELD_NUMBER, Some(&seed));
    assert_eq!((passes, &again), (1, &seed));
    assert!(warm == cold, "the same program with and without the seed");
}

/// A `Holder` whose `any` may hold a `Holder`: cycle-capable, as `Tree` is by its fields.
const HOLDER_V1: &str = "class Tree { parent: Tree | null = null; kids: Tree[] = []; }
class Holder { held: any = null; n: number = 1; }
let last: Holder | null = null;
function hold(h: Holder): number { last = h; h.held = h; return h.n; }
function main() {
  const t = new Tree();
  const kid = new Tree();
  kid.parent = t;
  t.kids.push(kid);
  const h = new Holder();
  const g = h;
  console.log(t.kids.length, hold(h), g.n);
  console.log(last === h);
}
";

/// A class stays cycle-capable where the edit takes its last cycle away, so the version swaps: the
/// collector may have the running program's objects on its lists, and the new code releases them
/// as the old did.
#[test]
fn a_class_that_was_cycle_capable_stays_so() {
    // Both versions keep h in last. Only the cycle changes, not who keeps the argument.
    let edited = HOLDER_V1.replace("h.held = h;", "h.held = 1;");
    let holder = |src: &str| {
        let (_, seed, _) = lower(src, None);
        seed.names("adt Holder") && seed.cycle_capable("adt Holder")
    };
    assert!(
        holder(HOLDER_V1) && !holder(&edited),
        "the edit takes the cycle away"
    );
    assert_eq!(change(HOLDER_V1, &edited), None);
    // Not the other way: the running program's objects aren't known to the collector.
    let now = change(&edited, HOLDER_V1).unwrap_or_default();
    assert!(
        now.starts_with("class Holder is now cycle-capable"),
        "{now}"
    );
}

/// The classes and implementation tables the trace glue of a cycle's objects dispatches on are
/// carried too: the next version of a program with the cycle collector takes one pass.
#[test]
fn a_seed_carries_the_tables_the_trace_glue_dispatches_on() {
    let src = "interface Part { size(): number; }
class Leaf implements Part { owner: Tree | null = null; size(): number { return 1; } }
class Wide extends Leaf { more: Tree[] = []; override size(): number { return 2; } }
class Tree { parts: Part[] = []; }
function main() {
  const t = new Tree();
  const leaf = new Leaf();
  const wide: Leaf = new Wide();
  leaf.owner = t;
  wide.owner = t;
  t.parts.push(leaf);
  t.parts.push(wide);
  console.log(t.parts[0].size() + t.parts[1].size());
}
";
    let (cold, seed, _) = lower(src, None);
    assert!(seed.names("adt Tree"), "its objects are counted");
    let (warm, again, passes) = lower(src, Some(&seed));
    assert_eq!((passes, &again), (1, &seed));
    assert!(warm == cold, "the same program with and without the seed");
    let edited = src.replace("return 2;", "return 3;");
    let (cold, _, _) = lower(&edited, None);
    let (warm, _, passes) = lower(&edited, Some(&seed));
    assert_eq!(passes, 1, "an edit of code");
    assert!(warm == cold, "the edited program with and without the seed");
}

/// A program that writes through an `any`, and a class whose field no code gives another value. The
/// objects are counted already, which alone would restart.
const WRITES_ANY: &str = "class Leaf { name: string = \"leaf\"; }
class Holder { leaf: Leaf = new Leaf(); }
class Other { n: number = 0; }
function write(o: any): void { o.n = 2; }
function main() {
  const h = new Holder();
  const same = h;
  const leaf = h.leaf;
  const show = () => same.leaf.name + leaf.name;
  const other = new Other();
  write(other);
  console.log(show(), h.leaf.name, other.n);
}
";

/// A class that an `any` holds from this version on: its fields may get other values by names no
/// code says, which the old version's functions took to stay (lent_read.rs).
#[test]
fn a_class_newly_held_as_an_any_that_is_written_through_restarts() {
    let held = WRITES_ANY.replace("  write(other);", "  write(other);\n  write(h);");
    let now = change(WRITES_ANY, &held).unwrap_or_default();
    assert!(
        now.starts_with("class Holder is now held as an `any`"),
        "{now:?}"
    );
    // Both hold it already.
    assert_eq!(change(&held, &held.replace("= 2;", "= 3;")), None);
}
