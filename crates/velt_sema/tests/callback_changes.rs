//! An array or object given to a call beside a closure that captures it, or beside itself under
//! another name, is shared when the code that runs may write its type while it only borrows it
//! (#5472, `ownership::exclusive` overlap.rs `share_written`). The type is then counted, so an
//! element the callee passes on outlives a push. A callback that only reads costs nothing.

mod common;

use common::hir_walk::{exprs, func};
use common::programs::{load_src, ok_src};
use velt_sema::hir::{Callee, ExprKind, Intrinsic};

const DECLS: &str = "\
type H = { xs: string[] };
const add = (q: string[]): void => { q.push(\"b\"); };
const len = (q: string[]): number => q.length;
const put = (q: string[]): void => { q[q.length] = \"b\"; };
const num = (q: number[]): void => { q.push(1); };
const grow = (h: H): void => { h.xs = []; };
const all = [add];
class K { n: number = 0; constructor(q: string[]) { add(q); } }
class E { n: number = 0; constructor(q: string[], g: (x: string) => void) { g(q[0]); } }
function step(q: string[]) { add(q); }
let kept: string[] = [];
const keep = (q: string[]): void => { kept = q; };
function same(q: string[]): string[] { return q; }
function each(q: string[], g: (x: string) => void) { for (let i = 0; i < q.length; i++) { g(q[i]); } }
function run(h: H, g: (x: string) => void) { g(h.xs[0]); }
function two(b: string[], c: string[]) { b.forEach((x) => { add(c); }); }
";

/// How many values function `f` of the program `src` shares.
fn count(src: &str) -> usize {
    let p = ok_src(src);
    let share = |k: &ExprKind| {
        matches!(
            k,
            ExprKind::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                ..
            }
        )
    };
    let f = func(&p, "f");
    exprs(f).into_iter().filter(|e| share(&e.kind)).count()
}

/// [`count`] of the program `DECLS` + `f` + a `main` calling it.
fn shares(f: &str) -> usize {
    let main = "function main() { const xs = [\"a\"]; const h: H = { xs: [\"a\"] }; \
                f(xs, h); console.log(xs.length, h.xs.length); }";
    count(&format!("{DECLS}{f}\n{main}\n"))
}

fn body(b: &str) -> String {
    format!("function f(b: string[], h: H) {{ {b} }}")
}

#[test]
fn what_a_callback_may_write_is_shared() {
    for b in [
        "b.forEach((x) => { add(b); });",
        "b.forEach((x) => { step(b); });",
        "b.forEach((x) => { all[0](b); });",
        "b.forEach((x) => { new K(b); });",
        "b.forEach((x) => { add(same(b)); });",
        "b.forEach((x) => { [1].forEach((k) => { add(b); }); });",
        "each(b, (x) => { add(b); });",
        "new E(b, (x) => { add(b); });",
        "run(h, (x) => { grow(h); });",
        "const o = [\"a\"]; b.forEach((x) => { add(o); const c = b; add(c); });",
        "b.forEach((x) => { keep(b); add(kept); });",
        "b.forEach((x) => { put(b); });",
        "let n = 0; const g = b.flatMap((x) => { n++; add(b); return [x]; }); console.log(g.length, n);",
        "const o = [\"a\"]; b.forEach((x) => { add(o); console.log(same(b).length); });",
    ] {
        assert_eq!(shares(&body(b)), 1, "{b}");
    }
}

/// The call that gives one array under two names shares one of them.
#[test]
fn one_array_as_two_params_is_shared_where_it_is_given() {
    assert_eq!(shares(&body("two(b, b);")), 1);
}

/// A number assigned by index, or pushed, is no read of the array.
#[test]
fn a_number_put_into_the_array_is_shared() {
    for put in [
        "q[q.length] = 1;",
        "q[0] += 1;",
        "q.push(1);",
        "q.length = 0;",
    ] {
        let f = format!(
            "const put = (q: number[]): void => {{ {put} }};
function f(b: number[]) {{ b.forEach((x) => {{ put(b); }}); }}"
        );
        let main = "function main() { const xs = [1]; f(xs); console.log(xs.length); }";
        assert_eq!(count(&format!("{f}\n{main}\n")), 1, "{put}");
    }
}

/// What is written through an `any` has no type to tell it by: any array may be.
#[test]
fn a_write_through_any_may_be_of_every_array() {
    let wide = "const wide = (q: any): void => { q.length = 0; };\n";
    let f = |b: &str| format!("{wide}{}", body(b));
    assert_eq!(shares(&f("b.forEach((x) => { wide(b); });")), 1);
    assert_eq!(shares(&f("b.forEach((x) => { len(b); });")), 0);
}

#[test]
fn a_callback_that_writes_no_such_type_costs_nothing() {
    for b in [
        "b.forEach((x) => { console.log(b.length); });",
        "b.forEach((x) => { console.log(len(b)); });",
        "b.map((x) => b[0] + x);",
        "each(b, (x) => { console.log(b.length); });",
        "const ns = [1]; b.forEach((x) => { num(ns); console.log(b.length); });",
        "const o = [\"a\"]; b.forEach((x) => { add(o); console.log(b.length, b[0], len(b)); });",
        "const o = [\"a\"]; b.forEach((x) => { [1].forEach((k) => { add(o); len(b); }); });",
    ] {
        assert_eq!(shares(&body(b)), 0, "{b}");
    }
}

/// Changing the array in the callback itself is still refused.
#[test]
fn a_callback_that_changes_the_array_itself_is_refused() {
    let f = body("b.forEach((x) => { b.push(x); });");
    let main = "function main() { f([\"a\"], { xs: [] }); }";
    let (_, diags) = load_src(&format!("{DECLS}{f}\n{main}\n")).check();
    assert!((diags.iter()).any(|d| d.message.contains("this call may modify it")));
}

/// Declarations for what a callback may keep: another reference to an array or to the object it is
/// in, under which anything may change it later.
const KEEPERS: &str = "\
let held: H | null = null;
const names = new Map<string, string[]>();
function store(q: string[]): void { kept = q; }
function hold(h: H): void { held = h; }
";

/// How many values `f` with body `b` shares beside `KEEPERS`. No function here replaces a field
/// `xs`, which is a reason of its own to share it (#4579).
fn shares_kept(b: &str) -> usize {
    let decls: String = (DECLS.lines())
        .filter(|l| !l.contains("h.xs = []"))
        .map(|l| format!("{l}\n"))
        .collect();
    let main = "function main() { f([\"a\"], { xs: [\"a\"] }); }\n";
    count(&format!("{decls}{KEEPERS}{}\n{main}", body(b)))
}

#[test]
fn what_a_callback_may_keep_is_shared() {
    for b in [
        "b.forEach((x) => { kept = b; });",
        "b.forEach((x) => { store(b); });",
        "b.forEach((x) => { keep(b); });",
        "b.forEach((x) => { kept = same(b); });",
        "b.forEach((x) => { names.set(x, b); });",
        "const l: string[][] = []; b.forEach((x) => { if (l.length == 0) { l.push(b); } });",
        "b.forEach((x) => { [1].forEach((k) => { kept = b; }); });",
        "h.xs.forEach((x) => { kept = h.xs; });",
        "h.xs.forEach((x) => { held = h; });",
        "h.xs.forEach((x) => { hold(h); });",
        "h.xs.forEach((x) => { const { xs } = h; kept = xs; });",
        "each(b, (x) => { kept = b; });",
        "const g = b.map((x) => b); console.log(g.length);",
        "let n = 0; const g = b.flatMap((x) => { n++; kept = b; return [x]; }); console.log(g.length, n);",
        "b.forEach((x) => { const g = () => b; kept = g(); });",
        "b.forEach((x) => { const c = b; const e = c; kept = e; });",
    ] {
        assert_eq!(shares_kept(b), 1, "{b}");
    }
}

#[test]
fn a_callback_that_keeps_nothing_costs_nothing() {
    for b in [
        "b.forEach((x) => { console.log(len(b), b.length, b[0]); });",
        "b.forEach((x) => { kept = [x]; console.log(b.length); });",
        "let n = 0; const g = b.flatMap((x) => { n += b.length; return [x]; }); console.log(g.length, n);",
        "b.forEach((x) => { for (const y of b) { console.log(y); } });",
        "const c = [\"a\"]; b.forEach((x) => { kept = c; console.log(b === c); });",
    ] {
        assert_eq!(shares_kept(b), 0, "{b}");
    }
}

/// std's functions that copy or walk an array keep only its elements, as the call's type arguments
/// say: `T` is no array there. A share here would count `number[]` in the whole program.
#[test]
fn an_array_std_copies_or_walks_is_not_kept() {
    let shares = |f: &str, call: &str| {
        count(&format!(
            "{f}\nfunction f() {{ const b = [1, 2]; let t = 0; {call} console.log(t); }}\n\
             function main() {{ f(); }}\n"
        ))
    };
    for (f, call) in [
        ("", "t += b.concat(b).length;"),
        // Through a C function.
        ("", "const c: u8[] = [1, 2]; t += c.concat(c).length as f64;"),
        ("", "b.forEach((x) => { t += b.slice().length; });"),
        ("", "b.forEach((x) => { t += b.filter((y) => y > x).length; });"),
        ("", "b.forEach((x) => { t += b.map((y) => y + x).length + b.indexOf(x); });"),
        ("", "b.forEach((x) => { t += [...b, x].length + b.concat([x]).length; });"),
        (
            "function g(a: number[], b: number[]): number { return a.slice().length + b.length; }",
            "t += g(b, b);",
        ),
        (
            "function g(a: number[], b: number[]): number {
               let t = 0; a.forEach((x, i) => { t += b[i]; }); return t;
             }",
            "t += g(b, b);",
        ),
        (
            "function g(a: number[], b: number[]): boolean {
               return a.length === b.length && a.every((x, i) => x === b[i]);
             }",
            "if (g(b, b)) { t++; }",
        ),
        (
            "function g<T>(a: T[], b: T[]): number { return a.slice().length + b.concat(a).length; }",
            "t += g(b, b);",
        ),
        // Functions that call each other in a circle and return an array of their own, as std's
        // multiplication of bigints.
        (
            "function g(a: number[], b: number[]): number[] {
               return a.length < b.length ? h(b, a) : h(a, b);
             }
             function h(a: number[], b: number[]): number[] {
               if (b.length < 2) { return [a[0]]; }
               return g(a.slice(1), b.slice(1));
             }",
            "t += g(b, b).length;",
        ),
        (
            "class Q<T> { xs: T[] = []; n(o: T[]): number { return this.xs.length + o.slice().length; } }",
            "const q = new Q<number>(); b.forEach((x) => { t += q.n(b); });",
        ),
    ] {
        assert_eq!(shares(f, call), 0, "{f} {call}");
    }
    // One that does keep it, given as the `T` of a generic function or class.
    for (f, call) in [
        (
            "const all: number[][] = []; function put<T>(xs: T[], x: T): void { xs.push(x); }",
            "b.forEach((x) => { put(all, b); });",
        ),
        (
            "class Q<T> { last: T | null = null; set(x: T): void { this.last = x; } }
             const q = new Q<number[]>();",
            "b.forEach((x) => { q.set(b); });",
        ),
        (
            "let kept: number[] = []; function id<T>(x: T): T { return x; }",
            "b.forEach((x) => { kept = id(b); });",
        ),
        (
            "let kept: number[] = [];
             function even(q: number[], n: number): number[] { return n > 0 ? odd(q, n - 1) : q; }
             function odd(q: number[], n: number): number[] { return n > 0 ? even(q, n - 1) : [n]; }",
            "b.forEach((x) => { kept = odd(b, x); });",
        ),
        (
            "let kept: number[] = [];
             function up(q: number[], n: number): void { if (n > 0) { down(q, n - 1); } }
             function down(q: number[], n: number): void { up(q, n); if (n == 1) { kept = q; } }",
            "b.forEach((x) => { up(b, x); });",
        ),
    ] {
        assert_eq!(shares(f, call), 1, "{f} {call}");
    }
}

/// A function value not known where it is called is one of the program's: it keeps the array if
/// one of those that can be given it does.
#[test]
fn a_function_value_keeps_what_the_values_of_the_program_keep() {
    let shares = |values: &str| {
        count(&format!(
            "let kept: number[] = []; let word = \"\";
             const fs: ((q: number[]) => number)[] = [];
             const others: ((s: string) => void)[] = [(s) => {{ word = s; }}];
             {values}
             function f() {{ const b = [1, 2]; b.forEach((x) => {{ console.log(fs[0](b)); }}); }}
             function main() {{ f(); others[0](word); console.log(kept.length); }}
             main();\n"
        ))
    };
    for v in [
        "fs.push((q) => q.length);",
        "fs.push((q) => { let t = 0; for (const x of q) { t += x; } return t + q.slice().length; });",
        "function sum(q: number[]): number { return q[0] + q.length; } fs.push(sum);",
        "fs.push(() => { kept = [1]; return 1; });",
        // That one is only passed to a call: it is in no array.
        "fs.push((q) => q.length);
         function run(g: (q: number[]) => number): number { return g([1]); }
         console.log(run((q) => { kept = q; return 1; }));",
    ] {
        assert_eq!(shares(v), 0, "{v}");
    }
    for v in [
        "fs.push((q) => { kept = q; return 1; });",
        "fs.push((q) => q.length); fs.push((q) => { kept = q; return 1; });",
        "function hold(q: number[]): number { kept = q; return 1; } fs.push(hold);",
        "class A { q: number[] = []; hold(q: number[]): number { this.q = q; return 1; } }
         const a = new A(); fs.push((q) => a.hold(q));",
        // A closure in a module constant's initializer.
        "type O = { g: (q: number[]) => number };
         function make(g: (q: number[]) => number): O { return { g: g }; }
         const o = make((q) => { kept = q; return 1; }); fs.push((q) => 1); fs[0] = o.g;",
    ] {
        assert_eq!(shares(v), 1, "{v}");
    }
}

/// The same for the object the array is in: what the callback runs on it is followed.
#[test]
fn a_callback_may_keep_the_object_the_array_is_in() {
    let shares = |b: &str| {
        count(&format!(
            "\
let kept: string[] = [];
let own: Own | null = null;
class Own {{
  xs: string[] = [\"a\"]; n: number = 0;
  get items(): string[] {{ return this.xs; }}
  save(): void {{ own = this; }}
  count(k: number): number {{ return k > 0 ? this.count(k - 1) : this.xs.length; }}
  // Two circles: that `back` and `next` return `xs` is known only once `down` and `pick` are.
  down(k: number): string[] {{
    if (k < 1) {{ return this.xs; }}
    const r = this.back(k - 1);
    return r.length > k ? r.slice() : [];
  }}
  back(k: number): string[] {{ return this.down(k); }}
  pick(k: number): string[] {{
    if (k < 1) {{ return this.xs; }}
    kept = this.next(k - 1);
    return [];
  }}
  next(k: number): string[] {{ return this.pick(k); }}
}}
function text<T>(q: T): number {{ return `${{q}}`.length; }}
function read(o: Own): number {{ let n = 0; for (const x of o.xs) {{ n += x.length; }} return n; }}
function f() {{ const o = new Own(); o.xs.forEach((x) => {{ {b} }}); }}
function main() {{ f(); console.log(kept.length, own === null); }}
"
        ))
    };
    for b in [
        "kept = o.xs;",
        "kept = o.items;",
        "own = o;",
        "o.save();",
        "console.log(o.pick(3).length);",
    ] {
        assert_eq!(shares(b), 1, "{b}");
    }
    // A conversion runs the program's hooks: `Own` has none that keeps it, `Loud` below one.
    assert_eq!(shares("console.log(`${o}`);"), 0);
    assert_eq!(shares("console.log(text(o));"), 0);
    let loud = "\
let kept: string[] = [];
class Loud { xs: string[] = [\"a\"]; toString(): string { kept = this.xs; return \"l\"; } }
function f() { const o = new Loud(); o.xs.forEach((x) => { text(o); }); }
function text<T>(q: T): number { return `${q}`.length; }
function main() { f(); console.log(kept.length); }
";
    assert_eq!(count(loud), 1);
    for b in [
        "console.log(o.xs.length, x);",
        "console.log(read(o));",
        "console.log(o.count(3));",
        "console.log(o.down(3).length);",
        "console.log(o.items.length);",
        "const q = o.items; console.log(q.length);",
        "const { n } = o; console.log(n);",
        "kept = [x]; console.log(o.n);",
    ] {
        assert_eq!(shares(b), 0, "{b}");
    }
}
