//! What a check marks by its place in a body, for the lowering to know what can throw there: the reads
//! a test before them says the value of (`hir::Program::tested_reads`), and what throws though the body
//! doesn't show it (`throwing_ops`). And for the check itself: what throws as no error of the program
//! (`Ctx::hidden_throws`).

use super::differential::{edit, reloads, Differential, Reload};

/// The read stands where it stood and is of the same value, but the test before it is of another now:
/// it may be refused, which the caller's `catch` takes.
#[test]
fn a_read_whose_test_an_edit_takes_away_may_throw() {
    for read in ["return x;", "return x as number;"] {
        let src = format!(
            "function read(x: any, y: any): number {{
  if (typeof x === \"number\") {{ {read} }}
  return 0;
}}
function main() {{
  try {{ console.log(read(1, 2), read(\"a\", 2)); }} catch {{ console.log(\"caught\"); }}
}}
"
        );
        // (Each version the reload takes is compared with the cold one.)
        edit(&src, "typeof x ", "typeof y ");
    }
}

/// A literal that got longer moves what is after it in the body: the marks move with it.
#[test]
fn a_longer_literal_moves_what_a_check_marked() {
    for read in [
        "if (typeof x === \"number\") { return x; } return s.length;",
        "try { return x as number; } catch { return s.length; }",
        "try { return n!; } catch { return s.length; }",
        // A string has a `length` too (`ObjectViews::strings`).
        "const o = x as { length: number }; return o.length + s.length;",
    ] {
        let src = format!(
            "function read(x: any, n: number | null): number {{ const s = \"a\"; {read} }}
function main() {{ console.log(read(1, null), read(\"b\", 2)); }}
"
        );
        let longer = src.replacen("\"a\"", "\"longer\"", 1);
        let out = reloads(&src, &[longer, src.clone()]);
        assert!(
            out.iter().all(|r| matches!(r, Reload::Warm)),
            "{read}: {out:?}"
        );
    }
}

/// A cast's error is no error of a function that says it throws none. The call an edit writes where the
/// cast stood throws one that is: the cold check reports it, so the reload may not take the edit.
#[test]
fn a_call_where_a_cast_stood_throws_what_it_throws() {
    // (With what `raise` throws written and not.)
    for raise in ["Bad throws TypeError", "Bad"] {
        let src = format!(
            "class Bad extends Error {{ extra = 1; }}
function raise(e: Error): {raise} {{ throw new TypeError(e.message); }}
function keep(e: Error): Bad {{ if (e.message === \"raise\") return raise(e); return e as Bad; }}
function read(e: Error): Bad throws never {{ return e as Bad; }}
function main() {{ console.log(read(keep(new Bad(\"a\"))).message); }}
"
        );
        let edited = src.replacen("never { return e as Bad;", "never { return raise(e);", 1);
        assert_ne!(src, edited);
        // (One the reload took would be built cold beside it, which reports the error.)
        let mut d = Differential::start(&[("main.velt", &src)]).expect("the program builds");
        let out = d.reload(&[("main.velt", &edited)]);
        assert!(matches!(out, Reload::Refused(_)), "{raise}: {out:?}");
    }
}

/// An edit that writes through an `any` may be the first whose refused write a `catch` gets
/// (`refusals_caught`). Lowering goes by that, and the cold front end takes the edit; the check before
/// stopped a debug compiler, which knew no one that read it.
#[test]
fn the_first_refused_write_that_a_catch_may_get_needs_a_cold_check() {
    let src = "type P = { a: number; b: string };
type Tree = { at: Leaf | null; n: number }; type Leaf = { of: Tree; n: number; many: Tree[] };
type TreeV = { at: LeafV | null; n: number }; type LeafV = { of: TreeV; n: number };
class Box<T> { constructor(public of: T, public next: Box<T> | null = null) {} }
function hold<T>(x: T): any { const all: any = [new Box(x)]; return all; }
function tree(t: Tree): void { const v = t as unknown as TreeV; v.n = 2; console.log(t.n, v.at === null); }
async function later(xs: number[]): Promise<string[]> { return Promise.all(xs.map(async (x) => { await sleep(1); return `${x}`; })); }
function fails(n: number): number { if (n > 90) throw new TypeError(\"no\"); return n; }
const far = (t: Tree): number => 1;
async function main() {
  const p: P = { a: 1, b: \"b\" }; const t: Tree = { at: null, n: 1 }; t.at = { of: t, n: 3, many: [t] };
  const held = hold(p);
  try { console.log(fails(3), held[0].of.a, await later([1, 2]), await spawn(async () => [{ q: 1 }].length)); } catch (e) { console.log(e); }
}
";
    let edited = src.replacen("=> 1;", "=> { const x: any = t; x.n = 4; return 1; };", 1);
    assert_ne!(src, edited);
    let out = reloads(src, &[edited]);
    assert!(matches!(&out[..], [Reload::Refused(_)]), "{out:?}");
}

/// A build that starts from what the running version counts may count a type for that alone (here `Error`, as
/// one that a transfer copies); the reload's program is then what a build without that start makes.
#[test]
fn a_type_counted_for_the_start_alone_is_no_difference() {
    let src = "type P = { a: number; b: string }; type V = { a: number };
type Tree = { at: Leaf | null; n: number }; type Leaf = { of: Tree; n: number; many: Tree[] };
type TreeV = { at: LeafV | null; n: number }; type LeafV = { of: TreeV; n: number };
class Box<T> { constructor(public of: T, public next: Box<T> | null = null) {} }
class Pair<A, B> { constructor(public a: A, public b: Box<B>) {} }
function rows<T>(x: any): Box<T>[] { return x as Box<T>[]; }
function pairs<A, B>(x: any): Pair<A, Box<B>>[] { return x as Pair<A, Box<B>>[]; }
function maps<T>(x: any): Map<string, T[]> { return x as Map<string, T[]>; }
function hold<T>(x: T): any { const all: any = [new Box(x)]; return all; }
function view(p: P): void { const v = p as unknown as V; v.a = 5; console.log(p.a, v.a, p.b); }
function tree(t: Tree): void { const v = t as unknown as TreeV; v.n = 2; console.log(t.n, v.at === null); }
async function later(xs: number[]): Promise<string[]> { return Promise.all(xs.map(async (x) => { await sleep(1); return `${x}`; })); }
function fails(n: number): number { if (n > 90) throw new TypeError(\"no\"); return n; }
const far = (p: P, t: Tree, a: any): number => { let n = 1; return n + 2; };
const other = (p: P, t: Tree): number => { let n = 1; return n + 3; };
async function main() {
  const p: P = { a: 1, b: \"b\" }; view(p); const t: Tree = { at: null, n: 1 }; tree(t); t.at = { of: t, n: 3, many: [t] };
  const held = hold(p); const r = rows<V>(held); r[0].of.a = 3;
  const m = new Map<string, P[]>(); m.set(\"k\", [p]); const mm: any = m; console.log(maps<P>(mm).size);
  console.log(far(p, t, held), other(p, t));
  try { console.log(fails(3), held[0].of.a, await later([1, 2]), await spawn(async () => [{ q: 1 }].length)); } catch (e) { console.log(e); }
}
";
    let edited = src.replacen(
        "return n + 2;",
        "const l = [p] as unknown as V[]; l[0].a = 4; return n;",
        1,
    );
    let next = edited.replacen("let n = 1;", "let n = 2;", 1);
    assert!(edited != src && next != edited);
    let out = reloads(src, &[edited, next, src.to_string()]);
    assert!(out.iter().all(|r| matches!(r, Reload::Warm)), "{out:?}");
}
