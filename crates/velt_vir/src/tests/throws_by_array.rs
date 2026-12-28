//! A generic function over a `T[]` throws what a proxy's trap does only for the arrays that may be
//! views of a proxy (lower/can_throw/ `Source::Viewed`): one of `bool[]` returns its result plainly
//! in a program whose `f64[]`s may be.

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

/// With a view of one array type, what reads an array of that type may throw, and nothing else does.
#[test]
fn a_view_of_one_type_is_none_of_another() {
    let texts = lower_src(&TABLES.replace("VIEW", "w.names = some([\"b\"]) as string[];"));
    assert!(method_throws(&texts, "nameLength"));
    assert!(!method_throws(&texts, "put") && !method_throws(&texts, "at"));
    let numbers = lower_src(&TABLES.replace("VIEW", "w.state = some([1.5]) as number[];"));
    assert!(method_throws(&numbers, "put") && method_throws(&numbers, "at"));
    assert!(!method_throws(&numbers, "nameLength"));
    // Of small numbers alone: `put` writes both tables.
    let small = lower_src(&TABLES.replace("VIEW", "w.place = some([1.5]) as f32[];"));
    assert!(method_throws(&small, "put") && !method_throws(&small, "at"));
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
function first(list: string[], depth: number): number { return depth > 0 ? first(list, depth - 1) : list[0].length; }
const list: any = new Proxy([\"x\", \"y\"], { get(t: any, k: string | symbol): any { if (k === \"1\") { throw new TypeError(\"trap\"); } return t[k]; } });
const names = list as string[];
try { console.log(bag(2), named(2), shape(2), first(names, 2), first([\"a\"], 1)); } catch { console.log(\"caught\"); }
",
    );
    let throws = |end: &str| {
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(end));
        f.unwrap_or_else(|| panic!("no `{end}`:\n{v}")).ret != vir::Ty::F64
    };
    for name in ["_V3bag", "_V5named", "_V5shape"] {
        assert!(!throws(name), "{name}");
    }
    assert!(throws("_V5first"));
}
