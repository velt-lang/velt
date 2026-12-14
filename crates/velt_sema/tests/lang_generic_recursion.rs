//! Generic recursion whose type arguments grow (`f<T>` calling `f<T[]>`) has infinitely many
//! instantiations: it is reported at the growing call instead of hanging the requirement passes
//! (JSON forms, `Record` keys, thrown types) or lowering. Recursion with the same type
//! arguments still compiles.

mod common;

use std::sync::mpsc;
use std::time::Duration;

use common::programs::{err_src, load_src, ok_src};

/// The errors of `src`, failing the test if checking takes more than a few seconds.
fn quick_errors(src: &'static str) -> String {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(err_src(src));
    });
    rx.recv_timeout(Duration::from_secs(30))
        .expect("checking a growing generic recursion did not finish")
}

#[test]
fn growing_recursion_through_json_parse_is_reported_quickly() {
    let e = quick_errors(
        "type Box<T> = { v: T };
         function f<T>(s: string, n: i64): string {
           if (n == 0) { return JSON.stringify(JSON.parse<Box<T>>(s)); }
           return f<T[]>(s, n - 1);
         }
         function main() { console.log(f<i64>(\"{}\", 0)); }",
    );
    assert!(
        e.contains("instantiating `f<T[]>` from `f<T>` grows without end"),
        "{e}"
    );
    assert!(e.contains("`f` calls itself with `T[]`"), "{e}");
}

#[test]
fn growing_recursion_through_record_keys_is_reported_quickly() {
    let e = quick_errors(
        "function f<K>(r: Record<string, K>, n: i64): i64 {
           return n == 0 ? 0 : f<Record<string, K>>({}, n - 1);
         }
         function main() { console.log(f<i64>({}, 1)); }",
    );
    assert!(
        e.contains("instantiating `f<Record<string, K>>` from `f<K>` grows without end"),
        "{e}"
    );
}

#[test]
fn mutual_growing_recursion_names_the_cycle() {
    let e = quick_errors(
        "function f<T>(x: T, n: i64): i64 { return n == 0 ? 0 : g<T[]>([x], n - 1); }
         function g<U>(x: U, n: i64): i64 { return h<U>(x, n); }
         function h<V>(x: V, n: i64): i64 { const k = (y: V): i64 => f<V>(y, n); return k(x); }
         function main() { console.log(f<i64>(1, 3)); }",
    );
    assert!(
        e.contains("instantiating `g<T[]>` from `f<T>` grows without end"),
        "{e}"
    );
    assert!(
        e.contains("`f` calls `g` with `T[]`, which calls `f` again through `h`"),
        "{e}"
    );
    assert_eq!(e.matches("grows without end").count(), 1, "{e}");
}

#[test]
fn growing_method_recursion_through_new_is_reported() {
    let e = quick_errors(
        "class Box<T> {
           v: T;
           constructor(v: T) { this.v = v; }
           deep(n: i64): i64 { return n == 0 ? 0 : new Box<T[]>([this.v]).deep(n - 1); }
         }
         function main() { console.log(new Box<i64>(1).deep(3)); }",
    );
    assert!(e.contains("grows without end"), "{e}");
}

#[test]
fn recursion_with_the_same_type_arguments_compiles() {
    ok_src(
        "type Box<T> = { v: T };
         function f<T>(s: string, n: i64): string {
           if (n == 0) { return JSON.stringify(JSON.parse<Box<T>>(s)); }
           return f<T>(s, n - 1);
         }
         function g<T>(x: T, n: i64): i64 { return n == 0 ? 0 : h<T>(x, n - 1); }
         function h<U>(x: U, n: i64): i64 { return n == 0 ? 0 : g<U>(x, n - 1); }
         function swap<A, B>(a: A, b: B, n: i64): i64 { return n == 0 ? 0 : swap<B, A>(b, a, n - 1); }
         function main() {
           console.log(f<i64>(\"{\\\"v\\\":1}\", 2), g<i64>(1, 5), swap<i64, string>(1, \"a\", 3));
         }",
    );
}

#[test]
fn a_growing_call_outside_a_cycle_compiles() {
    ok_src(
        "function leaf<T>(x: T): i64 { return 1; }
         function f<T>(x: T): i64 { return leaf<T[]>([x]) + leaf<T[][]>([[x]]); }
         function main() { console.log(f<i64>(1)); }",
    );
}

/// Field initializers constructing their own class with growing type arguments, in two ways at
/// each step: counting their errors stops along each chain and in all (#372), so checking ends.
#[test]
fn growing_field_initializers_in_two_ways_finish() {
    let src = "class E1 extends Error {}
         function call<E>(f: () => i64 throws E): i64 throws E { return f(); }
         function mkf<E>(): () => i64 throws E { return (): i64 throws E => 1; }
         function never(): bool { return false; }
         class Pair<T> { a: i64 = 0; }
         class Grow<E> {
           n: i64 = never() ? new Grow<Grow<E>>().n + new Grow<Pair<E>>().n : call<E>(mkf<E>());
         }
         function main() {
           try { console.log(new Grow<E1>().n); } catch (e) { console.log(\"caught\"); }
         }";
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(common::programs::load_src(src).check().1.len());
    });
    rx.recv_timeout(Duration::from_secs(30))
        .expect("checking growing field initializers did not finish");
}

/// The error union of initializers growing in three ways is long; the message shows its first
/// members and a count instead of hundreds of kilobytes.
#[test]
fn a_long_error_union_is_shortened_in_messages() {
    let e = quick_errors(
        "class E1 extends Error {}
         function call<E>(f: () => i64 throws E): i64 throws E { return f(); }
         function mkf<E>(): () => i64 throws E { return (): i64 throws E => 1; }
         function never(): bool { return false; }
         class Pair<T> { a: i64 = 0; }
         class Tri<T> { a: i64 = 0; }
         class Grow<E> {
           n: i64 = never()
             ? new Grow<Grow<E>>().n + new Grow<Pair<E>>().n + new Grow<Tri<E>>().n
             : call<E>(mkf<E>());
         }
         class Grow2<E> {
           n: i64 = never()
             ? new Grow2<Grow<E>>().n + new Grow2<Pair<E>>().n + new Grow<Tri<E>>().n + new Grow2<Tri<E>>().n
             : call<E>(mkf<E>());
         }
         function f1(): void {
           try { console.log(new Grow<E1>().n + new Grow2<E1>().n); } catch (e) { console.log(\"caught\"); }
         }
         function main() { f1(); }",
    );
    assert!(e.contains("the error type here is not known yet"), "{e}");
    assert!(e.contains("more)`"), "{e}");
    assert!(e.len() < 2000, "{e}");
}

/// `src` checks without errors, failing the test if checking takes more than a few seconds.
fn quick_ok(src: &'static str) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let l = common::programs::load_src(src);
        let (p, d) = l.check();
        let errors = d.iter().any(|d| d.is_error());
        let _ = tx.send(
            (p.is_some() && !errors)
                .then(String::new)
                .unwrap_or(l.render(&d)),
        );
    });
    let e = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("checking a guarded generic recursion did not finish");
    assert!(e.is_empty(), "unexpected diagnostics:\n{e}");
}

const IS_PRIMITIVE: &str = "type Primitive = string | number | boolean | null | undefined;
     function isPrimitive(v: unknown): v is Primitive {
       return v === null || (typeof v !== \"object\" && typeof v !== \"function\");
     }";

/// A growing call in the branch of a type predicate that rules out objects, with an object type
/// as the grown argument (issue #1251): the requirement passes carry what the body needs (JSON
/// forms, printed and copied values, deferred types) through it to a finite set of types.
#[test]
fn growing_recursion_behind_a_primitive_predicate_compiles() {
    let src: &'static str = Box::leak(
        format!(
            "{IS_PRIMITIVE}
             type Wrapped<T> = T extends object ? T : {{ value: T }};
             function wrap<T>(x: T): string {{
               if (isPrimitive(x)) {{
                 const inner: Wrapped<T> = {{ value: x }} as unknown as Wrapped<T>;
                 return wrap({{ value: x }}) + String(inner !== null);
               }}
               console.log(x);
               const copy = [x, x];
               return JSON.stringify(x) + copy.length;
             }}
             function main() {{ console.log(wrap(1), wrap(\"a\"), wrap({{ a: 1 }})); }}"
        )
        .into_boxed_str(),
    );
    quick_ok(src);
}

/// The guard must be on the parameter that grows, its type must exclude objects, the call must be
/// in the branch where it holds and the grown argument must be an object type.
#[test]
fn growing_recursion_the_predicate_does_not_bound_is_reported() {
    for (body, call) in [
        (
            "if (isPrimitive(x)) return f(x, { value: y });",
            "f<T, { value: U }>",
        ),
        (
            "if (isPrimitive(x)) return f<T | null, U>(null, y);",
            "f<T | null, U>",
        ),
        (
            "if (!isPrimitive(x)) return f({ value: x }, y);",
            "f<{ value: T }, U>",
        ),
        (
            "if (isPrimitive(x)) {} else return f({ value: x }, y);",
            "f<{ value: T }, U>",
        ),
        (
            "if (isSmall(x)) return f({ value: x }, y);",
            "f<{ value: T }, U>",
        ),
    ] {
        let src = format!(
            "{IS_PRIMITIVE}
             function isSmall(v: unknown): v is number | {{ n: number }} {{ return typeof v === \"number\"; }}
             function f<T, U>(x: T, y: U): number {{ {body} return 0; }}
             function main() {{ console.log(f(1, 2)); }}"
        );
        let e = quick_errors(Box::leak(src.into_boxed_str()));
        assert!(
            e.contains(&format!("instantiating `{call}`")),
            "{body}\n{e}"
        );
        assert!(e.contains("grows without end"), "{body}\n{e}");
    }
}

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
    let e = quick_errors(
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
