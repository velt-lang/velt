//! The look for views of objects (velt_sema `view_refusal/kept.rs`) is left out of a reload where the program says
//! of them what it said in the kept check: each kind of fact is told by an edit that changes only it. A debug
//! compiler looks beside it, and compares what both find.

mod common;

use common::kept::{each_of, kept, padded};
use common::programs::load_src;
use velt_sema::CheckOptions;

/// Each of `edits` of function `far`, put in and taken out again: what replaces `HERE;`, and why the whole
/// program is asked.
fn each(src: &str, edits: &[(&str, Option<&str>)]) {
    each_of(src, edits, |kept| {
        kept.views_over_the_whole_program().map(str::to_string)
    });
}

/// The checks of locks went over the whole program: they go by what is written too.
const LOCKS: Option<&str> = Some("the checks before it went over the whole program");

const PROGRAM: &str = "type P = { a: number; b: string; c?: number }; type V = { a: number };
type R = { a: number }; type L = { length: number; k?: number };
class K { n = 1; m = 2; }
function view(p: P): void { const v = p as unknown as V; v.a = 5; console.log(p.a, v.a, p.b); }
function write(p: P): void { p.a = 6; p.c = 1; }
function any(p: P): void { const x: any = p; console.log(x.a); }
function list(a: any): void { const l = a as L; console.log(l.length, l); }
function count(s: L): number { return s.length; }
function far(p: P, r: R, k: K, a: any, xs: number[]): void { let n = 1; HERE; console.log(n, r.a, k.n); }
function main() {
  const p: P = { a: 1, b: \"b\" };
  view(p); write(p); any(p); list([1]); console.log(count({ length: 2 }));
  far(p, { a: 2 }, new K(), 1, [1]);
}";

#[test]
fn an_edit_that_says_nothing_new_takes_the_answer() {
    each(
        PROGRAM,
        &[
            ("n = n * 2 - 1;", None),
            ("if (n > 3) return;", None),
            ("n += p.a;", None),
            // Another function writes it too, and another converts one.
            ("p.a = 7;", None),
            ("console.log(p.a);", None),
        ],
    );
}

#[test]
fn a_field_that_is_written_first_is_said() {
    each(
        PROGRAM,
        &[
            ("p.b = \"x\";", Some("the fields it writes")),
            ("k.n = 3;", LOCKS),
        ],
    );
}

#[test]
fn a_property_deleted_first_is_said() {
    // Taken out, the program's table still has it (a reload only adds to it): the function tells it.
    let told = |kept: &velt_sema::KeptCheck| {
        let why = kept.views_over_the_whole_program();
        why.map(|why| match why {
            "what it deletes" | "what a function writes or converts" => "told".to_string(),
            other => other.to_string(),
        })
    };
    each_of(PROGRAM, &[("delete p.c;", Some("told"))], told);
}

/// Which values a function writes, and what it does with a conversion, no table has: only the functions say it.
const VALUES: &str = "type P = { a: string | number; b: string }; type V = { a: string | number };
type L = { length: number; k?: number };
function view(p: P): void { const v = p as unknown as V; v.a = 5; console.log(p.a, v.a, p.b); }
function write(p: P): void { p.a = 6; }
function read(a: any): number { return (a as L).length; }
function show(l: L): void { console.log(l); }
function far(p: P, a: any): void { let n = 1; HERE; console.log(n, p.b); }
function main() { const p: P = { a: 1, b: \"b\" }; view(p); write(p); show({ length: 1 }); console.log(read([1])); far(p, [1, 2]); }";

/// A cast in generic code to a list: the look itself notes what the list's elements are converted to.
const ROWS: &str = "type P = { a: number; b: string }; type Row = { a: number };
function cast<T>(x: any): T { return x as T; }
function rows(a: any): void { const r = cast<Row[]>(a); r[0].a = 2; }
function far(p: P): void { let n = 1; HERE; console.log(n, p.a); }
function main() { const p: P = { a: 1, b: \"b\" }; const all = [p]; rows(all); far(p); console.log(all[0].a); }";

#[test]
fn a_list_that_generic_code_casts_to_is_looked_at_as_before() {
    each(ROWS, &[("n = n * 2 - 1;", None), ("p.a = 7;", LOCKS)]);
}

/// Passes after the look make types of their own here: for promises, tasks, what is thrown, and copies.
const LATER: &str = "type P = { a: number; b: string }; type V = { a: number };
class Item<T> { constructor(public value: T, public on: (t: T) => void) {} }
function view(p: P): void { const v = p as unknown as V; v.a = 5; console.log(p.a, v.a, p.b); }
function any(p: P): void { const x: any = p; console.log(x.a); }
async function later(xs: number[]): Promise<string[]> { return Promise.all(xs.map(async (x) => { await sleep(1); return `${x}`; })); }
function fails(n: number): number { if (n > 90) throw new TypeError(\"no\"); return n; }
function far(p: P): void { let n = 1; HERE; console.log(n, p.a); }
async function main() {
  const p: P = { a: 1, b: \"b\" }; view(p); any(p); far(p);
  const m = new Map<string, Item<number | string>>(); m.set(\"k\", new Item<number | string>(2, (t) => { console.log(t); }));
  for (const [k, i] of m) { i.on(i.value); console.log(k); }
  try { console.log(fails(3), await later([1, 2]), await spawn(async () => [{ q: 1 }].length)); } catch (e) { console.log(e); }
}";

#[test]
fn types_that_later_passes_make_are_none_of_the_look() {
    each(LATER, &[("n = n * 2 - 1;", None), ("n += p.a;", None)]);
}

const SAID: Option<&str> = Some("what a function writes or converts");

#[test]
fn the_type_of_a_value_that_is_written_first_is_said() {
    each(VALUES, &[("p.a = 8;", None), ("p.a = \"x\";", SAID)]);
}

#[test]
fn a_conversion_that_is_kept_first_is_said() {
    each(
        VALUES,
        &[("n += (a as L).length;", None), ("show(a as L);", SAID)],
    );
}

/// The edit that hands `p` over says nothing new: another function's object is cast there too, though nothing
/// else sees that one, and the write is there already.
const SEEN: &str =
    "class N { n = 1; } type O = { at: { n: number } }; type P = { at: N; b: string };
function fill(o: unknown): number { const f = o as O; f.at = { n: 5 }; return f.at.n; }
function far(p: P): void { let n = 1; HERE; console.log(n, p.b); }
function main() {
  const p: P = { at: new N(), b: \"b\" }; const own: P = { at: new N(), b: \"c\" };
  console.log(fill(own)); far(p); console.log(p.at.n);
}";

#[test]
fn an_object_that_is_cast_elsewhere_and_seen_here_is_found() {
    each(SEEN, &[("n += p.at.n;", None)]);
    // That makes another view, which only a cold check goes on with.
    let src = SEEN.replace("HERE;", &padded("n += 1;"));
    let edited = src.replacen(&padded("n += 1;"), &padded("n += fill(p);"), 1);
    let (l, kept) = (load_src(&edited), kept(&src));
    kept.prepare(&Default::default());
    let far = [("main".to_string(), "far".to_string())];
    let r = kept.reload(&l.modules, l.root, &far, (CheckOptions::default(), &[]));
    let why = r.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(why.contains("other views of objects"), "{why}");
}

/// An object given as another type without a cast: the place is one of a view, wherever an edit moves it to.
const GIVEN: &str = "type P = { a: number; b: string }; type V = { a: number };
function some(p: P): any { return p; }
function give(p: P): void { const v: V = some(p); v.a = 5; console.log(v); }
function far(p: P): void { let n = 1; HERE; const v: V = some(p); console.log(n, v.a); }
function main() { const p: P = { a: 1, b: \"b\" }; give(p); far(p); console.log(p.a); }";

#[test]
fn a_place_of_a_view_without_a_cast_is_one_after_an_edit() {
    each(GIVEN, &[("n = n * 2 - 1;", None), ("n += p.a;", None)]);
}

/// Generic code converts types here that nobody writes down: a pass before the look makes them, after others
/// that a reload makes for the edited function alone.
const NEW_TYPES: &str = "type P = { a: number; b: string }; type V = { a: number };
class Box<T> { constructor(public of: T) {} }
function rows<T>(x: any): Box<T>[] { return x as Box<T>[]; }
function hold<T>(x: T): any { const all: any = [new Box(x)]; return all; }
function view(p: P): void { const v = p as unknown as V; v.a = 5; console.log(p.a, v.a, p.b); }
async function later(xs: number[]): Promise<string[]> { return Promise.all(xs.map(async (x) => { await sleep(1); return `${x}`; })); }
function fails(n: number): number { if (n > 90) throw new TypeError(\"no\"); return n; }
function far(p: P): void { let n = 1; HERE; console.log(n, p.a); }
async function main() {
  const p: P = { a: 1, b: \"b\" }; view(p); far(p);
  const held = hold(p); const r = rows<V>(held); r[0].of.a = 3;
  try { console.log(fails(3), held[0].of.a, await later([1, 2]), await spawn(async () => [{ q: 1 }].length)); } catch (e) { console.log(e); }
}";

#[test]
fn types_that_generic_code_converts_have_the_same_names() {
    each(NEW_TYPES, &[("n = n * 2 - 1;", None), ("n += p.a;", None)]);
}

/// A record held as `any` and given as an object type without a cast: the question which records are cast says
/// itself that the place is one of a view, also of a type the look itself makes none of (one with a function in it).
const RECORD: &str = "type W = { a: number; b?: string };
function held(raw: any): void { const g: W = raw; g.a = 7; console.log(raw.a, g.a); }
function far(r: Record<string, number>): void { let n = 1; HERE; console.log(n, r[\"a\"]); }
function main() { const r: Record<string, number> = { a: 1 }; held(r); far(r); }";

#[test]
fn a_place_that_a_record_is_given_at_is_one_of_a_view_after_an_edit() {
    let edits = [("n = n * 2 - 1;", None), ("n += 1;", None)];
    each(RECORD, &edits);
    each(&RECORD.replace("b?: string", "f?: () => number"), &edits);
}

/// An object type whose field is written through an `any` is a view of a function too, once the program holds one
/// as an `any` (`Ctx::function_pairs`).
const FUNCTION: &str = "type L = { label?: string; n: number };
function note(x: any): void { x.label = \"a\"; }
function read(x: any): string { const l = x as L; return l.label ?? \"none\"; }
function far(p: L): void { let n = 1; HERE; console.log(n, p.n); }
function main() { const p: L = { n: 1 }; note(p); console.log(read(p)); far(p); }";

#[test]
fn a_function_first_held_is_another_view() {
    each(FUNCTION, &[("n = n * 2 - 1;", None)]);
    let src = FUNCTION.replace("HERE;", &padded("n += 1;"));
    let edited = src.replacen(&padded("n += 1;"), &padded("note(() => 1);"), 1);
    let (l, kept) = (load_src(&edited), kept(&src));
    kept.prepare(&Default::default());
    let far = [("main".to_string(), "far".to_string())];
    let r = kept.reload(&l.modules, l.root, &far, (CheckOptions::default(), &[]));
    let why = r.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(why.contains("other views of objects"), "{why}");
}

/// `P` is held as `any` in generic code alone, where a cast that needs no view copies it; an edit that holds one
/// itself makes it one like any other. The checks of locks go by such a first conversion too, and are asked
/// before the table of these types is.
const GENERIC: &str = "type P = { a: number; b: string }; type V = { a: number };
function read(x: any): number { const v = x as V; v.a = 5; return v.a; }
function pass<T>(t: T): number { return read(t); }
function far(p: P): void { let n = 1; HERE; console.log(n, p.a); }
function main() { const p: P = { a: 1, b: \"b\" }; console.log(pass(p)); far(p); }";

#[test]
fn an_object_first_held_by_other_than_generic_code_is_said() {
    let (without, with) = (padded("n += 1;"), padded("n += read(p);"));
    let why = |src: &str, from: &str, to: &str| {
        let (l, kept) = (load_src(&src.replacen(from, to, 1)), kept(src));
        kept.prepare(&Default::default());
        let far = [("main".to_string(), "far".to_string())];
        let r = kept.reload(&l.modules, l.root, &far, (CheckOptions::default(), &[]));
        match r {
            Ok(_) => kept.views_over_the_whole_program().map(str::to_string),
            Err(e) => Some(e.to_string()),
        }
    };
    let src = GENERIC.replace("HERE;", &without);
    assert_eq!(why(&src, &without, &with).as_deref(), LOCKS);
    // Taken out again, generic code alone holds one, and the cast makes no view of it.
    let out = why(&src.replacen(&without, &with, 1), &with, &without).unwrap_or_default();
    assert!(out.contains("no `any` holds any more"), "{out}");
}
