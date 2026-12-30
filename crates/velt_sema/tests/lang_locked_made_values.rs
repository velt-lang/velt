//! What a lock's callback may do with an object of a type that the program converts an `any` to
//! (module_state_made.rs, #8059): one made from a literal is of no class, any other may be of each.

mod common;

use common::programs::{err_src, ok_src};

/// A program that sees an `Odd` as a `Got`, a `Point` and an `Outer`, with `more` declared, and a callback that
/// does `run` with a locked `state`: `Plain`, which holds none of those, or `Full`.
fn program(state: &str, more: &str, run: &str) -> String {
    format!(
        "let ended = 0;
type Got = {{ is: \"some\"; names: string }} | {{ is: \"none\" }};
type Point = {{ x: number; y: number }};
type Outer = {{ n: number; at: Point }};
class Counts {{ [Symbol.dispose](): void {{ ended += 1; }} }}
class Odd {{ is: \"some\" = \"some\"; names = \"\"; x = 1; y = 2; n = 1; at: Point = {{ x: 1, y: 2 }}; counts = new Counts(); }}
function from(x: any): Got {{ return x as Got; }}
function point(x: any): Point {{ return x as Point; }}
function outer(x: any): Outer {{ return x as Outer; }}
class Plain {{ n = 0; }}
class Full {{ n = 0; got: Got = {{ is: \"none\" }}; all: Got[] = []; points: Point[] = []; by = new Map<string, Point>(); out: Outer = {{ n: 1, at: {{ x: 1, y: 1 }} }}; }}
interface Maker {{ make(n: number): Point; }}
class Same implements Maker {{ make(n: number): Point {{ return {{ x: n, y: n }}; }} }}
class Other implements Maker {{ make(n: number): Point {{ return point(new Odd()); }} }}
{more}
function main(): void {{
  const m = shared(new Mutex<{state}>(new {state}()));
  const odd: any = new Odd();
  const held = point(odd);
  const makers: Maker[] = [new Same(), new Other()];
  console.log(from(odd).is, outer(odd).n, held.x, ended);
  m.with((s) => {{ {run} }});
}}
"
    )
}

const MAKE: &str = "function make(s: string): Got { return s === \"\" ? { is: \"none\" } : { is: \"some\", names: s }; }
function at(n: number): Point { return { x: n, y: n }; }";

/// Checks every one of `all`, and says all that are not as they should be.
fn each(all: &[(&str, &str)], check: impl Fn(&str, &str) + std::panic::RefUnwindSafe) {
    let wrong: Vec<_> = (all.iter())
        .filter(|(more, run)| std::panic::catch_unwind(|| check(more, run)).is_err())
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn refused(state: &str, more: &str, run: &str) {
    let e = err_src(&program(state, &format!("{MAKE}\n{more}"), run));
    assert!(e.contains("may use module state: it uses `ended`"), "{e}");
}

#[test]
fn an_object_a_literal_made_is_of_no_class() {
    each(&[
        ("", "const p: Point = { x: 1, y: 2 }; s.n = p.x;"),
        ("", "const g = make(\"a\"); s.n = g.is === \"some\" ? g.names.length : 0;"),
        ("", "s.n = at(2).x;"),
        // One of two, a local given two, a `let` given later.
        ("", "const p = s.n > 1 ? at(1) : { x: 3, y: 4 }; s.n = p.y;"),
        ("", "let p = at(1); if (s.n > 1) { p = { x: 3, y: 4 }; } s.n = p.y;"),
        ("", "let p: Point | null = null; if (s.n > 1) { p = at(3); } s.n = p === null ? 0 : p.y;"),
        // Through functions, one that is generic too.
        ("function again(n: number): Point { const p = at(n); if (n > 2) return p; return { ...p, y: 3 }; }", "s.n = again(3).y;"),
        ("function boxed<T>(v: T, n: number): Point { return { x: n, y: n }; }", "s.n = boxed(\"a\", 1).x;"),
        ("function ping(n: number): Point { return pong(n); } function pong(n: number): Point { return ping(n); }", "if (s.n > 9) s.n = ping(1).x;"),
        ("class Maths { static twice(p: number): Point { return { x: p, y: p * 2 }; } }", "s.n = Maths.twice(2).y;"),
        // A spread of one, also where the program has a proxy.
        ("", "const p = at(1); const q = { ...p, x: 2 }; s.n = q.x + q.y;"),
        ("const seen = new Proxy({ a: 1 }, {});", "const p = at(1); s.n = p.x;"),
        // An error is no such object.
        ("", "try { if (s.n > 9) throw new Error(\"e\"); s.n = at(1).x; } catch (e: any) { s.n = 2; }"),
        // What it holds was made here too, and stays here.
        ("", "const o: Outer = { n: 1, at: { x: 1, y: 2 } }; s.n = o.at.y;"),
        ("function whole(n: number): Outer { return { n, at: at(n) }; }", "const o = whole(2); s.n = o.at.y + o.n;"),
        ("", "const o: Outer = { n: 1, at: at(1) }; o.at = { x: 4, y: 4 }; s.n = o.at.y;"),
        ("struct Pair { p: Point; n: number; }", "const v: Pair = { p: at(1), n: 1 }; s.n = v.p.x;"),
    ], |more, run| {
        ok_src(&program("Plain", &format!("{MAKE}\n{more}"), run));
    });
}

#[test]
fn any_other_may_be_of_each_class() {
    each(&[
        // From where it was put, whoever put it there.
        ("", "s.n = make(\"a\").is.length; const g = s.got; s.n += g.is === \"some\" ? g.names.length : 0; s.got = make(\"\");"),
        ("", "s.points.push(at(1)); const p = s.points[0]; s.n = p.x;"),
        ("", "s.points.push(at(1)); const p = s.points.pop(); s.n = p === undefined ? 0 : p.x;"),
        ("", "for (const p of s.points) s.n += p.x;"),
        ("", "const p = s.by.get(\"a\"); s.n = p === undefined ? 0 : p.x;"),
        ("", "const o = s.out; s.n = o.at.x; s.out = { n: 1, at: at(1) };"),
    ], |more, run| refused("Full", more, run));
    each(&[
        // A parameter, a capture, one given back.
        ("function end(p: Point): number { return p.x; }", "s.n = end(at(1));"),
        ("", "const p = held; s.n = p.x + at(1).x;"),
        ("function same(p: Point): Point { return p; }", "s.n = same(at(1)).x;"),
        // One it had before it was given another, or something in it.
        ("function end(p: Point): number { const n = p.x; p = at(1); return n + p.x; }", "s.n = end(at(1));"),
        ("function put(o: Outer): number { o.at = at(1); return 1; }", "s.n = put({ n: 1, at: at(1) });"),
        ("function last(all: Point[]): number { let n = 0; for (let p of all) { n += p.x; p = at(1); } return n; }", "s.n = last([]);"),
        // One of a type parameter that a closure has from outside, beside one that is known.
        ("function put<T>(m: Mutex<Plain>, v: T): void { m.with((s) => { const p = at(1); const w = v; s.n = p.x; }); }", "s.n = 1;"),
        ("class Slot<T> { v: T; constructor(v: T) { this.v = v; } put(m: Mutex<Plain>): void { m.with((s) => { const p = at(1); const w = this.v; s.n = p.x; }); } }", "s.n = 1;"),
        // One that a generic function ends, whatever it is called with.
        ("function same<T>(p: T): T { return p; }", "s.n = same<Point>(at(1)).x;"),
        ("function box<T>(v: T): { v: T } { return { v }; }", "s.n = box<Point>(at(1)).v.x;"),
        // One that was thrown.
        ("function fail(x: any): number { throw point(x); }", "try { s.n = fail(odd); } catch (e) { s.n = at(1).x; }"),
        // A function picked at run time.
        ("", "s.n = makers[0].make(1).x;"),
        ("abstract class Base { abstract make(): Point; } class Sub extends Base { make(): Point { return point(new Odd()); } }", "const b: Base = new Sub(); s.n = b.make().x;"),
        // In a variable that no expression of the callback gives its value.
        ("function walk(m: Mutex<Plain>, it: Iterator<Point>): void { m.with((s) => { const r = it.next(); if (!r.done) s.n = r.value.x + at(1).x; }); }", "s.n = 1;"),
        ("function walk(m: Mutex<Plain>, it: Iterable<Point>): void { m.with((s) => { for (const p of it) s.n += p.x + at(1).x; }); }", "s.n = 1;"),
        ("class Row { private all: Point[] = [point(new Odd())]; [Symbol.iterator](): Iterator<Point> { return this.all[Symbol.iterator](); } }
function walk(m: Mutex<Plain>, it: Row): void { m.with((s) => { for (const p of it) s.n += p.x + at(1).x; }); }", "s.n = 1;"),
        // Out of an object that an interface, or std, says less of.
        ("interface HasAt { at: Point; go(): number; } class Holder implements HasAt { at: Point; constructor(at: Point) { this.at = at; } go(): number { return 1; } }
function first(m: Mutex<Plain>, h: HasAt): void { m.with((s) => { s.n = h.at.x; }); }", "s.n = 1;"),
        ("function parsed(s: string): Point { return JSON.parse<Point>(s); }", "s.n = parsed(\"{}\").x;"),
        // A conversion, here or in one of the ways out of a function.
        ("", "const p = odd as Point; s.n = p.x;"),
        ("", "s.n = point(odd).x;"),
        ("function maybe(x: any, n: number): Point { if (n > 1) return point(x); return { x: 1, y: 1 }; }", "s.n = maybe(odd, 1).x;"),
        ("function maybe(x: any, n: number): Point { return n > 1 ? { x: 1, y: 1 } : point(x); }", "s.n = maybe(odd, 1).x;"),
        ("", "let p = at(1); if (s.n > 1) { p = point(odd); } s.n = p.x;"),
        ("", "const p = s.n > 9 ? (new Odd() as any) as Point : at(1); s.n = p.x;"),
        ("function later(x: any): Point { let p = at(1); const put = () => { p = point(x); }; put(); return p; }", "s.n = later(odd).x;"),
        // One that is converted, or takes the keys of another.
        ("class Text { is: \"some\" = \"some\"; names = \"a\"; get one(): Point { return point(new Odd()); } }", "const t = new Text(); s.n = t.one.x;"),
        ("function over(p: Point): Point { return { ...p, x: 2 }; }", "s.n = over(held).x;"),
        // What it holds came from elsewhere, or may be another's by now.
        ("", "const o: Outer = { n: 1, at: point(odd) }; s.n = o.n;"),
        ("function whole(p: Point): Outer { return { n: 1, at: p }; }", "s.n = whole(held).n;"),
        ("", "const o: Outer = { n: 1, at: at(1) }; o.at = point(odd); s.n = o.n;"),
        ("function put(o: { at: Point }, x: any): void { o.at = x as Point; }", "const o: Outer = { n: 1, at: at(1) }; put(o, odd); s.n = o.n;"),
        ("function put(o: Outer, x: any): void { o.at = x as Point; }
function whole(x: any): Outer { const o: Outer = { n: 1, at: at(1) }; put(o, x); return o; }", "s.n = whole(odd).n;"),
        ("function whole(x: any): Outer { const o: Outer = { n: 1, at: at(1) }; const put = () => { o.at = point(x); }; put(); return o; }", "s.n = whole(odd).n;"),
        ("function keep(all: Outer[], x: any): Outer { const o: Outer = { n: 1, at: at(1) }; all.push(o); all[0].at = point(x); return o; }", "s.n = keep([], odd).n;"),
// Put in through another variable, or as an `any`.
        ("function whole(x: any): Outer { const o: Outer = { n: 1, at: at(1) }; const same = o; same.at = point(x); return o; }", "s.n = whole(odd).n;"),
        ("function mark(x: any): void { x.toString = () => `${ended}`; }
function marked(n: number): Point { const p = at(n); mark(p); return p; }", "s.n = marked(1).x;"),
        // Two that give what the other gives.
        ("function ping(n: number): Point { return n > 1 ? pong(n) : at(n); } function pong(n: number): Point { return n > 2 ? ping(n) : point(new Odd()); }", "s.n = ping(1).x;"),
    ], |more, run| refused("Plain", more, run));
}

/// A union that a callback only ends, in whatever holds it, without looking at a member of it.
#[test]
fn a_union_that_only_ends_counts() {
    let of = |state: &str, run: &str| {
        format!("function end(m: Mutex<{state}>): void {{ m.with((xs) => {{ {run} }}); }}")
    };
    let all = [
        of("Got[]", "xs.pop();"),
        of("(Got | null)[]", "xs.pop();"),
        of("Got[][]", "xs.pop();"),
        of("[number, Got][]", "xs.pop();"),
        of("Map<string, Got>", "xs.clear();"),
        of("{ got: Got | null }", "xs.got = null;"),
        of("{ got?: Got }", "delete xs.got;"),
        format!(
            "class Slot<T> {{ v: T[] = []; }}\n{}",
            of("Slot<Got>", "xs.v.pop();")
        ),
        format!(
            "type Late<T> = {{ of: T }} | null;\n{}",
            of("Late<Got>[]", "xs.pop();")
        ),
        "function end<T>(m: Mutex<T[]>): void { m.with((xs) => { xs.pop(); }); }
function start(): void { end<Got>(new Mutex<Got[]>([])); }"
            .to_string(),
        // What an interface's value may be is known by who implements it.
        format!(
            "interface Ends {{ go(): number; }}
class Loud implements Ends {{ counts = new Counts(); go(): number {{ return 1; }} }}\n{}",
            of("Ends[]", "xs.pop();")
        ),
    ];
    let all: Vec<_> = all.iter().map(|more| (more.as_str(), "s.n = 1;")).collect();
    each(&all, |more, run| refused("Plain", more, run));
}

/// A union none of whose members the program converts an `any` to is what its literals made it.
#[test]
fn a_union_of_other_objects_does_not_count() {
    ok_src(&program(
        "Plain",
        "type Kind = { k: \"a\"; a: number } | { k: \"b\"; b: string };
function end(m: Mutex<Kind[]>): void { m.with((xs) => { xs.pop(); }); }",
        "s.n = 1;",
    ));
}
