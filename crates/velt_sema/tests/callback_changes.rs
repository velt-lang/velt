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
