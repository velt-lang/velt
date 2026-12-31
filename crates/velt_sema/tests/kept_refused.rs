//! Every error of the check of exclusive access (velt_sema `ownership/exclusive`) that a save can cause: a kept
//! check's reload, which asks again only those that reach the edited function, refuses it with the error a cold
//! check gives, wherever in the program that is.

mod common;

use common::kept::{kept, padded, reload};
use common::programs::err_src;

const FNS: &str = "class Row { n = 1; tags: string[] = [\"a\"]; }
type Flat = { x: number; y: number };
class Box { rows: Row[] = [new Row()]; ns: number[] = [1, 2]; flat: Flat = { x: 1, y: 2 }; }
class Acc { ns: number[] = [1]; add(n: number): void { this.ns.push(n); } }
function grow(xs: number[]): void { xs.push(1); }
function fill(a: number[], b: number[]): void { a.push(b.length); }
function apply(xs: number[], f: (v: number[]) => void): void { f(xs); }
function flat(p: Flat, n: number): number { return p.x * 10 + n; }
";

/// Each of `edits` of function `far` of [`FNS`] with `src` and the `main` given, and the error it brings: the
/// reload's is the first of the cold check. An edit that brings none goes well before and after each.
fn refused(src: &str, main: &str, edits: &[(&str, &str)]) {
    let src = format!("{FNS}{src}\nfunction main() {{ {main} }}");
    let src = src.replace("HERE;", &padded("n += 1;"));
    let one = kept(&src);
    let fine = || {
        reload(&one, &src, "far", ("n += 1;", "n = n * 2 - 1;")).unwrap();
        assert!(one.exclusive_asked_again().is_some(), "not by the answers");
    };
    fine();
    for (to, error) in edits {
        let whole = err_src(&src.replacen(&padded("n += 1;"), &padded(to), 1));
        assert!(whole.contains(error), "{to}: {whole}");
        let Err(why) = reload(&one, &src, "far", ("n += 1;", to)) else {
            panic!("{to}: taken, where a cold check says {whole}");
        };
        assert!(why.contains(error), "{to}: {why}");
        fine();
    }
}

#[test]
fn in_the_edited_function() {
    refused(
        "function far(b: Box, xs: number[]): number { let n = 1; HERE; return n + b.ns.length + xs.length; }",
        "const b = new Box(); let ys = [1]; grow(ys); fill(b.ns, ys); ys = []; b.flat.x = 3;
         apply(ys, (v) => { v.push(1); }); console.log(far(b, ys), flat(b.flat, 1));",
        &[
            ("fill(xs, xs);", "cannot use `xs` here: this call may modify it"),
            ("fill(b.ns, b.ns);", "cannot use `b.ns` here"),
            ("for (const x of xs) xs.push(x);", "cannot modify `xs` while a `for...of` loop"),
            ("for (const x of b.ns) grow(b.ns);", "cannot modify `b.ns` while a `for...of` loop"),
            ("flat(b.flat, (b.flat.x = 5));", "`b.flat` is already borrowed by this call"),
        ],
    );
}

#[test]
fn in_a_closure_of_the_edited_function() {
    let main = "let ys = [1]; grow(ys); ys = [2]; console.log(far(ys));";
    let changed = "cannot use `xs` here";
    refused(
        "function far(xs: number[]): number { let n = 1; xs.forEach((x) => { n += x; HERE; }); return n + xs.length; }",
        main,
        &[("xs.push(x);", changed), ("xs.length = n;", changed), ("grow(xs);", changed)],
    );
    // A function value that changes what it is given.
    refused(
        "function far(xs: number[]): number { let n = 1; apply(xs, (v) => { v.push(1); HERE; }); return n + xs.length; }",
        main,
        &[("xs = [];", changed)],
    );
}

#[test]
fn in_its_caller_and_the_callers_of_that() {
    let far = "function far(b: Box, xs: number[]): number { let n = 1; HERE; return n + b.ns.length + xs.length; }";
    let modified = "this call may modify";
    let edits = [
        ("grow(xs);", "cannot use `b` here"),
        ("xs.length = 0;", "cannot use `b` here"),
        ("grow(b.ns);", "cannot use `b.ns` here"),
        ("b.ns = [];", "cannot use `b.ns` here"),
        ("b.rows.push(new Row());", modified),
    ];
    let main = "const b = new Box(); grow(b.ns); console.log(top(b));";
    refused(
        &format!("{far}\nfunction top(b: Box): number {{ return far(b, b.ns); }}"),
        main,
        &edits,
    );
    // Two calls further up, the last of them a method's.
    refused(
        &format!(
            "{far}
             function mid(b: Box, xs: number[]): number {{ return far(b, xs); }}
             class Up {{ go(b: Box, xs: number[]): number {{ return mid(b, xs); }} }}
             function top(b: Box): number {{ return new Up().go(b, b.ns); }}"
        ),
        main,
        &edits,
    );
}

#[test]
fn in_a_loop_over_what_the_edited_function_changes() {
    let edits = [
        (
            "grow(b.ns);",
            "cannot modify `b` while a `for...of` loop iterates over `b.ns`",
        ),
        (
            "b.ns = [];",
            "cannot modify `b` while a `for...of` loop iterates over `b.ns`",
        ),
    ];
    refused(
        "function far(b: Box): number { let n = 1; HERE; return n + b.ns.length; }
         function mid(b: Box): number { return far(b); }
         function top(b: Box): number { let t = 0; for (const x of b.ns) { t += mid(b) + x; } return t; }",
        "const b = new Box(); grow(b.ns); console.log(top(b));",
        &edits,
    );
}

#[test]
fn in_a_closure_given_to_a_library() {
    // What the library's own code gets is of the program's type.
    let far =
        "function far(r: Row, rs: Row[]): number { let n = 1; HERE; return n + r.n + rs.length; }";
    let edits = [
        ("rs.push(new Row());", "cannot use `rs` here"),
        ("rs.pop();", "cannot use `rs` here"),
    ];
    for call in [
        "let t = 0; rs.forEach((r) => { t += far(r, rs); }); return t;",
        "return rs.map((r) => far(r, rs)).length;",
        "return rs.filter((r) => far(r, rs) > 1).length;",
        "return rs.reduce((t, r) => t + far(r, rs), 0);",
    ] {
        let src = format!("{far}\nfunction top(rs: Row[]): number {{ {call} }}");
        refused(
            &src,
            "const rs = [new Row()]; rs.push(new Row()); console.log(top(rs));",
            &edits,
        );
    }
}

#[test]
fn in_a_method_given_its_own_objects_part() {
    refused(
        "function far(a: Acc, xs: number[]): number { let n = 1; HERE; return n + a.ns.length + xs.length; }
         class More extends Acc { all(xs: number[]): number { return far(this, xs); } }
         function top(m: More): number { return m.all(m.ns); }",
        "const m = new More(); m.add(2); console.log(top(m));",
        &[("a.add(1);", "cannot use `m.ns` here"), ("a.ns = [];", "cannot use `m.ns` here")],
    );
}

#[test]
fn a_move_out_of_what_is_held() {
    refused(
        "class Res { n: number = 1; [Symbol.dispose]() {} }
         const held: Res[] = [];
         function keep(b: Res, a: Res): number { held.push(a); return b.n; }
         function far(): number { using q = new Res(); let n = 1; HERE; return n + q.n; }",
        "keep(new Res(), new Res()); console.log(far());",
        &[
            ("keep(new Res(), q);", "cannot move `q` out of its `using`"),
            ("keep(q, q);", "cannot move `q`"),
        ],
    );
}
