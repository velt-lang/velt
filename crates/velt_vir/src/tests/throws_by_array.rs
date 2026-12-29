//! A generic function over a `T[]` throws what an operation on a view may (a trap, an element of another
//! type, a refused write) only for the arrays that may be views (lower/can_throw/ `Source::Viewed`): one
//! of `bool[]` returns its result plainly in a program whose `f64[]`s may be.

use super::*;

/// A program with a view of a proxy that is a `number[]`, made at `VIEW`, whose trap throws.
const SRC: &str = "let boom = false;
const raw = (): any => new Proxy([1.5], { get(o: any, k: any): any { if (boom) { throw new RangeError(\"trap\"); } return o[k]; } });
function first<T>(xs: T[]): T { return xs[0]; }
function through<T>(xs: T[]): T { return first(xs); }
VIEW
try { console.log(through([true]), through(held())); } catch { console.log(\"caught\"); }
";

/// Does the instance of `through` or `first` whose symbol ends with `of` return its result as one
/// that may throw does?
fn throws(v: &vir::Program, name: &str, of: &str, plain: &vir::Ty) -> bool {
    let symbol = format!("_V{}{name}_T{}{of}", name.len(), of.len());
    let f = v.funcs.iter().find(|f| f.symbol == symbol);
    f.unwrap_or_else(|| panic!("no `{symbol}`:\n{v}")).ret != *plain
}

#[test]
fn a_generic_function_throws_for_the_arrays_that_may_be_views() {
    for view in [
        // In a body, a module's constant, a field's first value and a union.
        "function held(): number[] { return raw() as number[]; }",
        "const xs = raw() as number[]; function held(): number[] { return xs; }",
        "class A { xs = raw() as number[]; } function held(): number[] { return new A().xs; }",
        "function held(): number[] { const u = raw() as string | number[]; return typeof u === \"string\" ? [] : u; }",
    ] {
        let v = lower_src(&SRC.replace("VIEW", view));
        for name in ["first", "through"] {
            assert!(throws(&v, name, "f64", &vir::Ty::F64), "{name}, {view}");
            assert!(!throws(&v, name, "bool", &vir::Ty::Bool), "{name}, {view}");
        }
    }
}

/// A class with tables of numbers and of texts in a program that has std's `Proxy`, loaded by
/// `Reflect.has`, and a view of an object whose getter throws, so that what a view is asked for may
/// throw; and `VIEW`.
const TABLES: &str = "class Late { get t(): number { if (Math.random() < 2) { throw new RangeError(\"late\"); } return 1; } }
interface HasT { t: number }
const late: any = new Late();
function ofView(x: HasT): number { return x.t; }
const some = (x: any): any => Math.random() < 2 ? x : late;
class World {
  place: f32[] = [];
  state: number[] = [];
  names: string[] = [];
  put(s: i64, x: number): number { const p = this.place; p[s] = x as f32; this.state[s] = x; return x; }
  at(s: i64): number { return this.state[s]; }
  nameLength(s: i64): number { return this.names[s].length; }
}
const w = new World();
w.place.push(1.0 as f32); w.state.push(1); w.names.push(\"a\");
const m = new Map<string, number>([[\"a\", 1]]);
VIEW
try { console.log(Reflect.has(late, \"t\"), ofView(late as HasT), w.put(0, 2), w.at(0), w.nameLength(0), m.has(\"a\")); } catch { console.log(\"caught\"); }
";

/// Does the method `name` of `World` return its number as one that may throw does?
fn method_throws(v: &vir::Program, name: &str) -> bool {
    let end = format!("{}{name}", name.len());
    let own = |f: &&vir::Function| f.symbol.contains("5World") && f.symbol.ends_with(&end);
    let f = v.funcs.iter().find(own);
    f.unwrap_or_else(|| panic!("no method `{name}`:\n{v}")).ret != vir::Ty::F64
}

/// The type of every field read counted as one a view may have, as soon as the program had a proxy's
/// class: each method that touches an array threw, in a program without a single view.
#[test]
fn a_program_without_a_view_pays_nothing_for_its_arrays() {
    let v = lower_src(&TABLES.replace("VIEW", ""));
    for name in ["put", "at", "nameLength"] {
        assert!(!method_throws(&v, name), "{name}");
    }
}

/// With a view of one array type, what reads an array of that type may throw,
/// and nothing else does.
#[test]
fn a_view_of_one_type_is_none_of_another() {
    let with = |field: &str, made: &str| {
        let proxy = "const seen = (xs: any[]): any => new Proxy(xs, { get(o: any, k: any): any { if (k === \"1\") { throw new RangeError(\"trap\"); } return o[k]; } });";
        let v = lower_src(&TABLES.replace("VIEW", &format!("{proxy}\nw.{field} = seen({made};")));
        ["put", "at", "nameLength"].map(|name| method_throws(&v, name))
    };
    assert_eq!(with("names", "[\"b\"]) as string[]"), [false, false, true]);
    assert_eq!(with("state", "[1.5]) as number[]"), [true, true, false]);
    // Of small numbers alone: `put` writes both tables.
    assert_eq!(with("place", "[1.5]) as f32[]"), [true, false, false]);
}

/// Without a proxy a view may still hold an element of another type or a frozen array: what uses arrays
/// of its type may throw, and nothing else does.
#[test]
fn a_view_without_a_proxy_throws_for_its_type_alone() {
    for (view, throws) in [
        ("w.names = some([\"b\"]) as string[];", [false, false, true]),
        ("w.state = some([1.5]) as number[];", [true, true, false]),
        ("w.place = some([1.5]) as f32[];", [true, false, false]),
    ] {
        let v = lower_src(&TABLES.replace("VIEW", view));
        let found = ["put", "at", "nameLength"].map(|name| method_throws(&v, name));
        assert_eq!(found, throws, "{view}");
    }
}

/// A class whose private field a proxy's trap can't answer for beside a public one, one that no proxy
/// stands in for, and an object type taken apart, in a program with a proxy of `Held` whose traps throw.
const FIELDS: &str = "let boom = false;
const handler: any = {
  get(o: any, k: any): any { if (boom) { throw new RangeError(\"get\"); } return o[k]; },
  set(o: any, k: any, v: any): boolean { if (boom) { throw new RangeError(\"set\"); } o[k] = v; return true; },
};
class Held {
  #own = 1;
  open = 2;
  readOwn(): number { return this.#own; }
  writeOwn(x: number): number { this.#own = x; return x; }
  readOpen(): number { return this.open; }
  writeOpen(x: number): number { this.open = x; return x; }
}
class Shelf {
  count = 0;
  readCount(): number { return this.count; }
  writeCount(x: number): number { this.count = x; return x; }
  takeCount(): number { const { count } = this; return count; }
  get twice(): number { return this.count * 2; }
  set half(x: number) { this.count = x / 2; }
  readTwice(): number { return this.twice; }
  writeHalf(x: number): number { this.half = x; return x; }
}
class Tree {
  left: Tree | null = null;
  constructor(public value: number) {}
  sum(): number { return this.left !== null ? this.value + this.left.sum() : this.value; }
}
class HeldTree {
  left: HeldTree | null = null;
  constructor(public value: number) {}
  sumHeld(): number { return this.left !== null ? this.value + this.left.sumHeld() : this.value; }
}
const h = new Proxy(new Held(), handler) as Held;
const s = new Shelf();
function size(of: Set<number>): number { return of.size; }
const t = new Proxy(new HeldTree(1), handler) as HeldTree;
try { console.log(h.readOpen(), h.writeOpen(3), s.readCount(), s.writeCount(1), s.takeCount(), s.readTwice(), s.writeHalf(2), new Tree(1).sum(), t.sumHeld(), size(new Set([1]))); } catch { console.log(\"caught\"); }
const own = new Held();
console.log(own.readOwn(), own.writeOwn(2));
";

/// velt_sema marks each read of a field in a program that makes a proxy as one that may throw,
/// whatever the type: every method that read one of its own fields threw.
#[test]
fn a_field_no_trap_answers_for_throws_nothing() {
    let v = lower_src(FIELDS);
    let throws = |name: &str| {
        let end = format!("{}{name}", name.len());
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(&end));
        f.unwrap_or_else(|| panic!("no method `{name}`:\n{v}")).ret != vir::Ty::F64
    };
    for name in ["readOpen", "writeOpen", "sumHeld"] {
        assert!(throws(name), "{name}");
    }
    for name in [
        "readOwn",
        "writeOwn",
        "readCount",
        "writeCount",
        "takeCount",
    ] {
        assert!(!throws(name), "{name}");
    }
}

/// A list made on the spot is no view of a proxy: making an object that starts with one runs no trap.
#[test]
fn a_new_list_that_is_stored_is_no_view() {
    let v = lower_src(
        "class Bag { items: string[] = []; count: number = 0; }
class Named { items: string[]; constructor() { this.items = []; } }
function bag(depth: number): number { return depth > 0 ? bag(depth - 1) : new Bag().count; }
function named(depth: number): number { new Named(); return depth; }
function shape(depth: number): number { const s = { items: [\"a\"], n: 1 }; const l: string[] = depth > 1 ? [] : [\"b\"]; return s.n; }
function make(depth: number): string[] { return depth > 0 ? make(depth - 1) : []; }
function pass(list: string[], depth: number): number { const same = list; return depth > 0 ? pass(same, depth - 1) : depth; }
function made(depth: number): number { const l = make(depth); return pass(l, 1); }
function first(list: string[], depth: number): number { return depth > 0 ? first(list, depth - 1) : list[0].length; }
const list: any = new Proxy([\"x\", \"y\"], { get(t: any, k: string | symbol): any { if (k === \"1\") { throw new TypeError(\"trap\"); } return t[k]; } });
const names = list as string[];
try { console.log(bag(2), named(2), shape(2), first(names, 2), first([\"a\"], 1), made(2)); } catch { console.log(\"caught\"); }
",
    );
    let throws = |end: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(end));
        f.unwrap_or_else(|| panic!("no `{end}`:\n{v}")).ret != vir::Ty::F64
    };
    for name in ["_V3bag", "_V5named", "_V5shape", "_V4pass", "_V4made"] {
        assert!(!throws(name), "{name}");
    }
    assert!(throws("_V5first"));
}

/// Sorts, callbacks and records in a program whose getter throws, read through an `any`; and `VIEW`.
const BESIDE: &str = "class Late { get t(): number { if (Math.random() < 2) { throw new RangeError(\"late\"); } return 1; } }
const late: any = new Late();
const some = (x: any): any => Math.random() < 2 ? x : late;
const held: any = some(new Map<string, number>([[\"a\", 1]]));
const each: any = some(new Set([1]));
const text: any = some(\"abc\");
const fails = (v: any): any => { if (v !== 0) { throw new RangeError(\"given\"); } return v; };
class World {
  counts: Record<string, number> = {};
  names: Record<string, string> = {};
  least(a: number[]): number { a.sort((x, y) => x < y ? -1 : 1); return a[0]; }
  sum(m: Map<string, number>): number { let n = 0; m.forEach((v) => { n += v; }); return n; }
  sumOf(m: Set<number>): number { let n = 0; m.forEach((v) => { n += v; }); return n; }
  places(s: string): number { return s.replaceAll(\"b\", (m, at) => m + at).length; }
  count(k: string): number { put(this.counts, k, 1); return of(this.counts, k) ?? 0; }
  name(k: string): number { put(this.names, k, k); return of(this.names, k)!.length; }
}
function put<V>(r: Record<string, V>, k: string, v: V): void { r[k] = v; }
function of<V>(r: Record<string, V>, k: string): V | undefined { return r[k]; }
const w = new World();
VIEW
try {
  held.forEach(fails); each.forEach(fails); text.replace(\"b\", fails); text.replaceAll(\"b\", fails);
  console.log(late.t, w.least([2, 1]), w.sum(new Map([[\"a\", 1]])), w.sumOf(new Set([1])), w.places(\"abc\"), w.count(\"a\"), w.name(\"b\"));
} catch { console.log(\"caught\"); }
";

const METHODS: [&str; 6] = ["least", "sum", "sumOf", "places", "count", "name"];

/// std gave `forEach` and `replace` a function of its own that throws what one held as `any` does, and
/// the sort of a view was one for all arrays: each of these methods threw.
#[test]
fn what_an_any_runs_is_no_callback_of_the_program() {
    let v = lower_src(&BESIDE.replace("VIEW", ""));
    for name in METHODS {
        assert!(!method_throws(&v, name), "{name}");
    }
}

/// A sort may run a trap where an array of its type may be a view, and an operation on a record where
/// one of its type may be.
#[test]
fn a_sort_and_a_record_throw_for_their_own_types() {
    for (view, throws) in [
        ("w.least(some([2, 1]) as number[]);", "least"),
        (
            "w.counts = some({ a: 1 }) as Record<string, number>;",
            "count",
        ),
        (
            "w.names = some({ a: \"b\" }) as Record<string, string>;",
            "name",
        ),
    ] {
        let v = lower_src(&BESIDE.replace("VIEW", view));
        for name in METHODS {
            assert_eq!(method_throws(&v, name), name == throws, "{name}, {view}");
        }
    }
    let trap = "w.least(new Proxy([2, 1] as any[], { get(xs: any[], k: any): any { return fails((xs as any)[k]); } }) as any as number[]);";
    let v = lower_src(&BESIDE.replace("VIEW", trap));
    assert!(method_throws(&v, "least"), "{trap}");
}

/// A sort by a comparator that throws nothing keeps no note of where its elements came from.
#[test]
fn a_sort_that_cannot_throw_undoes_nothing() {
    for (cmp, undone) in [
        ("return a - b;", false),
        (
            "if (a > 4) { throw new RangeError(\"cmp\"); } return a - b;",
            true,
        ),
    ] {
        let v = lower_src(&format!(
            "function cmp(a: number, b: number): number {{ {cmp} }}
             try {{ console.log([3, 5, 1].sort(cmp)[0]); }} catch {{ console.log(\"caught\"); }}"
        ));
        let notes = |f: &vir::Function| f.symbol.contains("insertionUndone");
        assert_eq!(v.funcs.iter().any(notes), undone, "{cmp}\n{v}");
    }
}

/// Every array but those of a number, `bool` or `string` counted as one that may run a trap where one
/// of them may, and every such array in a program that makes no proxy.
#[test]
fn an_array_throws_for_the_type_of_its_elements() {
    const LISTS: &str = "class Point { constructor(public x: number) {} }
class Stone { constructor(public w: number) {} }
class World {
  points: Point[] = [];
  stones: Stone[] = [];
  rows: Point[][] = [];
  perhaps: (Stone | null)[] = [];
  point(x: number): number { this.points.push(new Point(x)); return x; }
  stone(x: number): number { this.stones.push(new Stone(x)); return x; }
  row(x: number): number { this.rows.push([new Point(x)]); return x; }
  maybe(x: number): number { this.perhaps.push(null); return x; }
}
const boom = (k: any): void => { if (k === \"1\") { throw new RangeError(\"trap\"); } };
const raw = (xs: any[]): any => MADE;
const w = new World();
w.stones = raw([new Stone(1)]) as Stone[];
try { console.log(w.point(1), w.stone(1), w.row(1), w.maybe(1), w.stones.length); boom(\"2\"); } catch { console.log(\"caught\"); }
";
    const PROXY: &str = "new Proxy(xs, { get(o: any, k: any): any { boom(k); return o[k]; } })";
    for made in [PROXY, "xs"] {
        let v = lower_src(&LISTS.replace("MADE", made));
        for name in ["point", "stone", "row", "maybe"] {
            assert_eq!(method_throws(&v, name), name == "stone", "{name}, {made}");
        }
    }
}

/// Whatever the program makes proxies of, a list throws where one of its type may be a view, and one of
/// a type no `any` is converted to doesn't.
#[test]
fn a_list_goes_by_its_views_whatever_the_proxies_are_of() {
    const TARGETS: &str = "class Props { n = 1; }
interface Sized { length: number }
class Point { constructor(public x: number) {} }
class World {
  counts: u32[] = [];
  points: Point[] = [];
  flags: bool[] = [];
  flag(x: number): number { this.flags.push(x > 0); return x; }
  count(x: number): number { this.counts.push(x as u32); return x; }
  point(x: number): number { this.points.push(new Point(x)); return x; }
}
const boom = (k: any): void => { if (k === \"1\") { throw new RangeError(\"trap\"); } };
const some = (x: any): any => x;
const over = (t: any): any => t;
MAKER
const w = new World();
w.counts = some([1, 2]) as u32[];
w.points = some([new Point(1)]) as Point[];
try { console.log(w.count(1), w.point(1), w.flag(1), String(made().a)); boom(\"2\"); } catch { console.log(\"caught\"); }
";
    const HANDLER: &str = "{ get(o: any, k: any): any { boom(k); return 1; } }";
    let given = |before: &str, target: &str| {
        format!("function made(): any {{ {before} return new Proxy({target}, {HANDLER}); }}")
    };
    let objects = [
        given("", "{}"),
        given("", "{ value: null } as any"),
        given("const first: any = {};", "first"),
        given("const p = new Props(); const all: any = p;", "all"),
        format!("function of(props: Props): any {{ const all: any = props; return new Proxy(all, {HANDLER}); }} function made(): any {{ return of(new Props()); }}"),
    ];
    let lists = [
        given("", "[1, 2] as any[]"),
        given("let first: any = {}; first = [1];", "first"),
        given("const first = some({});", "first"),
        given("const o = some([1]) as Sized;", "o"),
        given("const o: unknown = [1];", "o as any"),
        given("const o: object = [1];", "o"),
        given("", "new Proxy([1] as any[], {})"),
        given("const inner: any = [1]; const make = (): any => inner;", "make()"),
        format!("function of<T>(t: T): any {{ return new Proxy(t as any, {HANDLER}); }} function made(): any {{ return of([1]); }}"),
        format!("function of(...t: any[]): any {{ return new Proxy(t, {HANDLER}); }} function made(): any {{ return of(1); }}"),
        format!("function made(): any {{ const h: any = {HANDLER}; const l: any = [1]; return new Proxy(l, h); }}"),
    ];
    for maker in objects.iter().chain(&lists) {
        let v = lower_src(&TARGETS.replace("MAKER", maker));
        for (name, throws) in [("count", true), ("point", true), ("flag", false)] {
            assert_eq!(method_throws(&v, name), throws, "{name}, {maker}");
        }
    }
}

/// A `match` on a union asks the object it is a view of only where a member has a tag that the program
/// writes through another name.
#[test]
fn a_union_is_asked_only_for_a_tag_that_is_written() {
    const UNIONS: &str = "type On = { st: \"on\"; n: number } | { st: \"off\"; n: number };
class Point { constructor(public x: number) {} }
class World {
  of(v: number | Point): number { return typeof v === \"number\" ? v : v.x; }
  on(u: On): number { return u.st === \"on\" ? u.n : 0; }
}
const s: any = { st: \"on\", n: 2 };
const u = s as On;
WRITE
const w = new World();
try { console.log(w.of(1), w.of(new Point(2)), w.on(u)); } catch { console.log(\"caught\"); }
";
    for (write, asks) in [("", false), ("s.st = \"off\";", true)] {
        let v = lower_src(&UNIONS.replace("WRITE", write));
        assert!(!method_throws(&v, "of"), "{write}");
        assert_eq!(method_throws(&v, "on"), asks, "{write}");
    }
}
