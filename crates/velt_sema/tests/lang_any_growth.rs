//! Members whose results grow their own types, called through `any` (#4948): glue for such a
//! call stops at a bound at run time, so the program gets a warning where the member is written,
//! and an error when a growing call closes the cycle through glue
//! (`instantiation_cycles::any_growth`).

mod common;

use common::programs::{err_src, load_src, ok_src};

/// The warnings of `src` about members whose results grow their own types through `any`
/// (`instantiation_cycles::any_growth`), failing the test on an error.
fn any_growth_warnings(src: &str) -> Vec<String> {
    let l = load_src(src);
    let (p, d) = l.check();
    assert!(
        p.is_some() && d.iter().all(|d| !d.is_error()),
        "unexpected errors:\n{}",
        l.render(&d)
    );
    (d.iter())
        .filter(|d| d.message.contains("through `any`"))
        .map(|d| d.message.clone())
        .collect()
}

const BOX: &str = "class Box<T> {
       value: T;
       constructor(value: T) { this.value = value; }
       get(): T { return this.value; }
       wrap(): Box<{ value: T }> { return new Box({ value: this.value }); }
     }
";

/// A method whose result is its own class at a deeper argument, called through `any`, stops
/// past the glue's bound at run time (#4948): it is reported where it is written.
#[test]
fn a_growing_result_called_through_any_is_a_warning() {
    let w = any_growth_warnings(&format!(
        "{BOX}const held: any = new Box(1);\nconsole.log(held.wrap().value.value);"
    ));
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].starts_with("`wrap` returns `Box<{ value: T }>`, whose members return deeper"),
        "{w:?}"
    );
    // Called only on a typed value, or not at all through `any`: nothing to report.
    let typed = format!("{BOX}const b = new Box(1);\nconsole.log(b.wrap().wrap().value.value);");
    assert_eq!(any_growth_warnings(&typed), Vec::<String>::new());
    let other = format!("{BOX}const held: any = new Box(1);\nconsole.log(held.get());");
    assert_eq!(any_growth_warnings(&other), Vec::<String>::new());
}

/// A call by a computed key reads the member through `any` and calls the value: glue calls no
/// method by it, so it is no warning (#4954 review). An inherited method grows its subclass's
/// receiver as well.
#[test]
fn a_growing_result_by_a_computed_key_is_none_and_inherited_is_a_warning() {
    let computed = format!(
        "{BOX}const held: any = new Box(1);\nconst k = \"wr\" + \"ap\";\nconsole.log(held[k]());"
    );
    assert_eq!(any_growth_warnings(&computed), Vec::<String>::new());
    let inherited = format!(
        "{BOX}class Sub<T> extends Box<T> {{
           constructor(v: T) {{ super(v); }}
         }}
         const held: any = new Sub(1);\nconsole.log(held.wrap().value.value);"
    );
    assert_eq!(any_growth_warnings(&inherited).len(), 1);
}

/// Two classes returning each other at a deeper argument grow in turn: each method is reported.
/// A getter's glue is made whether or not the program reads it.
#[test]
fn growing_results_in_turn_and_getters_are_warnings() {
    let w = any_growth_warnings(
        "class Ping<T> {
           value: T;
           constructor(value: T) { this.value = value; }
           pong(): Pong<{ value: T }> { return new Pong({ value: this.value }); }
         }
         class Pong<T> {
           value: T;
           constructor(value: T) { this.value = value; }
           ping(): Ping<{ value: T }> { return new Ping({ value: this.value }); }
         }
         const ball: any = new Ping(2);
         console.log(ball.pong().ping().value.value);",
    );
    assert_eq!(w.len(), 2, "{w:?}");
    let w = any_growth_warnings(
        "class Chain<T> {
           value: T;
           constructor(value: T) { this.value = value; }
           get boxed(): Chain<T[]> { return new Chain([this.value]); }
         }
         const held: any = new Chain(1);
         console.log(held.value);",
    );
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("a read of `boxed` through `any`"), "{w:?}");
}

/// A result deeper than its receiver once (a method of a plain class, or one returning another
/// class's deeper type that does not come back) makes its glue and stops: no warning.
#[test]
fn a_result_deep_once_through_any_is_no_warning() {
    let w = any_growth_warnings(
        "class Leaf<T> {
           value: T;
           constructor(value: T) { this.value = value; }
         }
         class Grid {
           cells(): number[][][] { return [[[1]]]; }
         }
         class Holder<T> {
           value: T;
           constructor(value: T) { this.value = value; }
           leaf(): Leaf<T[]> { return new Leaf([this.value]); }
           same(): Holder<T> { return new Holder(this.value); }
         }
         const g: any = new Grid();
         const h: any = new Holder(1);
         console.log(g.cells().length, h.leaf().value, h.same().value);",
    );
    assert_eq!(w, Vec::<String>::new());
}

/// A growing call closed through glue: `Box<T>`'s `m` calls `f<T[]>`, which holds a `Box<U>` as
/// `any` and calls `m` through it, so each `Box`'s glue instantiates `m` deeper (#4948). It is
/// reported as other growing recursion is.
#[test]
fn a_growing_call_closed_through_any_is_reported() {
    let e = err_src(
        "class Box<T> {
           v: T;
           constructor(v: T) { this.v = v; }
           m(n: number): number {
             if (n == 0) { return 0; }
             return f<T[]>([this.v], n - 1) + 1;
           }
         }
         function f<U>(x: U, n: number): number {
           const a: any = new Box(x);
           return a.m(n);
         }
         console.log(f<number>(1, 3));",
    );
    assert!(
        e.contains("instantiating `f<T[]>` from `Box.m<T>` grows without end"),
        "{e}"
    );
    assert!(e.contains("(`Box.m` is called through `any`"), "{e}");
    // Not called through `any`: no glue calls `m`, and nothing grows.
    ok_src(
        "class Box<T> {
           v: T;
           constructor(v: T) { this.v = v; }
           m(n: number): number {
             if (n == 0) { return 0; }
             return f<T[]>([this.v], n - 1) + 1;
           }
         }
         function f<U>(x: U, n: number): number {
           const a: any = new Box(x);
           console.log(a.other);
           return n;
         }
         console.log(f<number>(1, 3));",
    );
}

/// Glue calls the methods the program calls through `any` by name: a call by a computed key
/// (`o[key]()`, known or not) reads the member and calls the value, which calls no method from
/// glue, so `m` is no edge and the program builds as Node runs it (#4954 review). A call of `m`
/// by name anywhere is.
#[test]
fn only_calls_by_name_reach_a_member_from_glue() {
    let shape = |call: &str| {
        format!(
            "class Box<T> {{
               v: T;
               constructor(v: T) {{ this.v = v; }}
               m(n: number): number {{ return n == 0 ? 0 : f<T[]>([this.v], n - 1) + 1; }}
             }}
             function f<U>(x: U, n: number): number {{
               const a: any = new Box(x);
               return a.v === undefined ? 0 : n;
             }}
             {call}
             console.log(f<number>(1, 3));"
        )
    };
    ok_src(&shape(
        "const o: any = { k(): number { return 5; } };
         const key = \"k\";
         console.log(o[key]());",
    ));
    ok_src(&shape(
        "function callBy(o: any, key: string): any { return o[key](); }
         const o: any = { k(): number { return 5; } };
         console.log(callBy(o, \"k\"));",
    ));
    let e = err_src(&shape(
        "const o: any = { m(n: number): number { return n; } };
         console.log(o.m(2));",
    ));
    assert!(e.contains("(`Box.m` is called through `any`"), "{e}");
}

/// A class inside an object type a member returns (`{ b: Box<T[]> }`) has its glue made too,
/// reached through the object's field: its growth is a warning. A result multiplying its type
/// (`T<[X, X, X]>`) is walked once per type, not per path.
#[test]
fn growth_through_an_object_result_and_by_width_are_warnings() {
    let w = any_growth_warnings(
        "class Box<T> {
           v: T;
           constructor(v: T) { this.v = v; }
           inner(): { b: Box<T[]> } { return { b: new Box([this.v]) }; }
         }
         const held: any = new Box(1);
         console.log(held.inner().b.inner().b.v);",
    );
    assert_eq!(w.len(), 1, "{w:?}");
    let w = any_growth_warnings(
        "class T<X> {
           v: X;
           constructor(v: X) { this.v = v; }
           grow(): T<[X, X, X]> { return new T<[X, X, X]>([this.v, this.v, this.v]); }
         }
         let t: any = new T(1);
         t = t.grow();
         console.log(JSON.stringify(t.v));",
    );
    assert_eq!(w.len(), 1, "{w:?}");
}
