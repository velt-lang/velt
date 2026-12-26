//! A record given to a parameter of a wider record type is copied for the call only where nothing
//! the call runs may write the record given or compare it; else it is a view of the one record
//! (`object_copies/record_views.rs`, #5518), whatever way the record gets to the write. What the
//! programs print is in the goldens `tests/golden/lang/record_wide_view_*.velt`.

mod common;

use common::hir_walk::{calls, func};
use common::programs::{err_src, ok_src};
use velt_sema::hir::{Callee, Intrinsic};

const TYPES: &str = "interface Meta { name?: string; [key: string]: string | undefined }
type Wide = Record<string, string | boolean | undefined>;";

/// `read(m, <arg>)`, whose body does `write` before it reads the copy of `m` it got. `m` is read
/// after the call: a new record nothing uses again is copied, as no one could tell.
fn program(decls: &str, ty: &str, arg: &str, write: &str) -> String {
    format!(
        r#"{TYPES}
{decls}
function read(o: Wide, x: {ty}): string {{
    {write}
    return String(o["c"]) + Object.keys(o).join();
}}
function main(): void {{
    const m: Meta = {{ name: "a", c: "b" }};
    const arg: {ty} = {arg};
    console.log(read(m, arg), m["c"]);
}}
main();"#
    )
}

/// What each program declares, the type of `x`, the argument for it and the write.
type Shape = (&'static str, &'static str, &'static str, &'static str);

/// How many records `main` passes as views.
fn views(src: &str) -> usize {
    let p = ok_src(src);
    (calls(func(&p, "main")).into_iter())
        .filter(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::AnyTo)))
        .count()
}

fn viewed(shapes: &[Shape]) {
    for (decls, ty, arg, write) in shapes {
        let src = program(decls, ty, arg, write);
        assert_eq!(views(&src), 1, "{decls}\n{write}");
    }
}

#[test]
fn a_write_to_the_record_given_through_the_objects_and_containers_that_hold_it_makes_it_a_view() {
    viewed(&[
        ("", "{ r: Meta }", "{ r: m }", r#"x.r["c"] = "new";"#),
        ("class B { r: Meta = {}; } class H extends B { constructor(r: Meta) { super(); this.r = r; } }", "B", "new H(m)", r#"x.r["c"] = "new";"#),
        (r#"class H { r: Meta = {}; set(r: Meta): H { this.r = r; return this; } go(): void { this.r["c"] = "new"; } }"#, "H", "new H().set(m)", "x.go();"),
        (r#"class H { #r: Meta = {}; set r(v: Meta) { this.#r = v; } go(): void { this.#r["c"] = "new"; } } const h = new H();"#, "H", "(h.r = m, h)", "x.go();"),
        ("class H { constructor(private q: Meta) {} get r(): Meta { return this.q; } }", "H", "new H(m)", r#"x.r["c"] = "new";"#),
        ("", "Meta[]", "[m]", r#"x[0]["c"] = "new";"#),
        ("", "Meta[]", "[m]", r#"const [y] = x; y["c"] = "new";"#),
        ("", "{ r: Meta }", "{ r: m }", r#"const { r } = x; r["c"] = "new";"#),
        ("", "Meta[]", "[m]", r#"for (const y of x) y["c"] = "new";"#),
        ("", "Map<string, Meta>", r#"new Map([["a", m]])"#, r#"for (const [k, y] of x) y["c"] = "new";"#),
        ("", "[number, Meta]", "[1, m]", r#"x[1]["c"] = "new";"#),
        ("class Box<T> { constructor(public v: T) {} }", "Box<Meta>", "new Box(m)", r#"x.v["c"] = "new";"#),
        ("", "Meta | undefined", "m", r#"const y: Meta = x ?? {}; y["c"] = "new";"#),
        ("", "{ r: Meta; k: number }", "{ r: m, k: 1 }", r#"const y: { r: Meta } = x; y.r["c"] = "new";"#),
        ("", "{ r: Meta }", "{ r: m }", r#"const y: { r: Meta } = { r: {} }; Object.assign(y, x); y.r["c"] = "new";"#),
        ("", "{ r: Meta }", "{ r: m }", r#"const y = { ...x }; y.r["c"] = "new";"#),
        ("", "Meta[]", "[m]", r#"const y = [...x]; y[0]["c"] = "new";"#),
        ("", "Meta[]", "[m]", r#"x.slice()[0]["c"] = "new";"#),
        ("", "Meta[]", "[m]", r#"x.map((q) => q)[0]["c"] = "new";"#),
        ("", "Set<Meta>", "new Set([m])", r#"for (const y of x) y["c"] = "new";"#),
        ("", "{ r: Meta }", "{ r: m }", r#"let y: Meta = {}; ({ r: y } = x); y["c"] = "new";"#),
        (r#"function w({ r }: { r: Meta }): void { r["c"] = "new"; }"#, "{ r: Meta }", "{ r: m }", "w(x);"),
        ("", "{ a: { b: { r: Meta } } }", "{ a: { b: { r: m } } }", r#"const y = x.a.b; y.r["c"] = "new";"#),
        (r#"type T = { k: "a"; r: Meta } | { k: "b" };"#, "T", r#"{ k: "a", r: m }"#, r#"if (x.k === "a") x.r["c"] = "new";"#),
    ]);
}

#[test]
fn a_write_to_the_record_given_through_module_state_and_fields_makes_it_a_view() {
    viewed(&[
        ("class S { static r: Meta = {}; }", "Meta", "(S.r = m, m)", r#"S.r["c"] = "new";"#),
        ("let g: Meta = {}; function setG(r: Meta): Meta { g = r; return r; }", "Meta", "setG(m)", r#"g["c"] = "new";"#),
        ("let g: Meta | null = null; function setG(r: Meta): Meta { g = r; return r; }", "Meta", "setG(m)", r#"if (g !== null) g["c"] = "new";"#),
        ("class H { r: Meta = {}; } const h = new H(); const a: any = h;", "Meta", "(a.r = m, m)", r#"h.r["c"] = "new";"#),
        ("class H { r: Meta = {}; } const h = new H();", "Meta", r#"(Reflect.set(h, "r", m), m)"#, r#"h.r["c"] = "new";"#),
        ("class H { r: Meta = {}; } const h = new H();", "Meta", "(Object.assign(h, { r: m }), m)", r#"h.r["c"] = "new";"#),
        ("interface I { r: Meta } class H { r: Meta = {}; } const h = new H(); function put<T extends I>(t: T, r: Meta): Meta { t.r = r; return r; }", "Meta", "put(h, m)", r#"h.r["c"] = "new";"#),
        (r#"let g: Meta = {}; function setG(r: Meta): Meta { g = r; return r; } function w(y: Meta = g): void { y["c"] = "new"; }"#, "Meta", "setG(m)", "w();"),
        ("const wm = new WeakMap<object, Meta>(); const key = {}; wm.set(key, {});", "Meta", "(wm.set(key, m), m)", r#"wm.get(key)!["c"] = "new";"#),
        ("const cache: Record<string, Meta> = {}; function get(k: string): Meta { return cache[k] ??= {}; }", "Meta", r#"(cache["k"] = m, m)"#, r#"get("k")["c"] = "new";"#),
        ("class H { r?: Meta; } const h = new H();", "Meta", "(h.r = m, m)", r#"h.r!["c"] = "new";"#),
    ]);
}

#[test]
fn a_write_to_the_record_given_through_locals_calls_and_closures_makes_it_a_view() {
    viewed(&[
        (
            "function id(r: Meta): Meta { return r; }",
            "Meta",
            "m",
            r#"id(x)["c"] = "new";"#,
        ),
        (
            "function id<T>(r: T): T { return r; }",
            "Meta",
            "m",
            r#"id(x)["c"] = "new";"#,
        ),
        (
            "",
            "Meta",
            "m",
            r#"const y = Object.keys(x).length > 0 ? x : {}; y["c"] = "new";"#,
        ),
        (
            "",
            "Meta",
            "m",
            r#"let y: Meta = {}; y = x; y["c"] = "new";"#,
        ),
        (
            "",
            "Meta",
            "m",
            r#"let y: Meta = {}; for (let i = 0; i < 2; i++) { y["c"] = "new"; y = x; }"#,
        ),
        (
            "",
            "Meta",
            "m",
            r#"let y: Meta = {}; [1].forEach(() => { y = x; }); y["c"] = "new";"#,
        ),
        (
            "",
            "Meta",
            "m",
            r#"function w(y: Meta): void { y["c"] = "new"; } w(x);"#,
        ),
        (
            r#"function w(...ys: Meta[]): void { ys[0]["c"] = "new"; }"#,
            "Meta",
            "m",
            "w(x);",
        ),
        (
            "",
            "Meta",
            "m",
            r#"try { throw x as any; } catch (e: any) { (e as Meta)["c"] = "new"; }"#,
        ),
        (
            "",
            "Meta",
            "m",
            r#"let a: Meta = {}, b: Meta = x; [a, b] = [b, a]; a["c"] = "new";"#,
        ),
    ]);
}

#[test]
fn a_comparison_or_a_kept_copy_makes_it_a_view() {
    viewed(&[
        (
            "let seen: unknown = null;",
            "Meta",
            "m",
            "if (seen === o) return \"same\"; seen = x;",
        ),
        (
            "let last: Wide | null = null; function later(m: Meta): void { m[\"c\"] = \"new\"; }",
            "Meta",
            "m",
            "last = o;",
        ),
    ]);
}

#[test]
fn a_function_type_written_out_at_each_place_is_one_type() {
    let src = r#"function read(o: Record<string, ((n: number) => string) | null>, x: Record<string, (n: number) => string>): number {
    x["b"] = (n) => "b" + n;
    return Object.keys(o).length;
}
function main(): void {
    const m: Record<string, (n: number) => string> = { a: (n) => "a" + n };
    console.log(read(m, m));
}
main();"#;
    assert_eq!(views(src), 1);
}

#[test]
fn a_call_that_writes_no_such_record_copies() {
    for (decls, ty, arg, write) in [
        ("", "number", "1", ""),
        (
            "",
            "Record<string, number>",
            "{}",
            r#"for (const k in o) x[k] = 1;"#,
        ),
        // Written by the program, where no copy lives.
        (
            "function w(r: Meta): void { r[\"c\"] = \"new\"; } w({});",
            "number",
            "1",
            "",
        ),
        ("", "string[]", "[]", r#"for (const k in o) x.push(k);"#),
    ] {
        let src = program(decls, ty, arg, write);
        assert_eq!(views(&src), 0, "{decls}\n{write}");
    }
}

#[test]
fn a_value_the_record_given_cannot_hold_written_to_the_parameter_is_refused() {
    for write in [
        r#"o["c"] = true;"#,
        r#"if (x > 0) { for (const k in o) o[k] = false; }"#,
    ] {
        let e = err_src(&program("", "number", "1", write));
        assert!(
            e.contains("is given to writes a `boolean` to it, which a `Meta` cannot hold"),
            "{write}\n{e}"
        );
    }
    // One it can hold is written to it.
    let src = program("", "number", "1", r#"o["c"] = "new";"#);
    assert_eq!(views(&src), 1);
}

/// How many conversions of a call's result to a wider record in `main` are views.
fn result_views(decls: &str, body: &str) -> usize {
    views(&format!(
        r#"type S = Record<string, string>; type W = Record<string, string | number | undefined>;
const kept: S = {{ c: "a" }};
{decls}
function main(): void {{
    {body}
}}
main();"#
    ))
}

#[test]
fn a_call_that_may_return_a_record_other_code_holds_gives_a_view() {
    let read = r#"const w: W = r(); kept["c"] = "b"; console.log(w["c"]);"#;
    for decls in [
        "function r(): S { return kept; }",
        "function q(): S { return kept; } function r(): S { return q(); }",
        "function id<T>(x: T): T { return x; } function r(): S { return id(kept); }",
        "function r(): S { const o: S = {}; made.push(o); return o; } const made: S[] = [];",
    ] {
        assert_eq!(result_views(decls, read), 1, "{decls}");
    }
}

#[test]
fn a_call_s_new_record_and_one_that_gets_another_kind_of_value_are_copied() {
    let read = r#"const w: W = r(); kept["c"] = "b"; console.log(w["c"]);"#;
    for decls in [
        "function r(): S { return {}; }",
        "function r(): S { return { ...kept }; }",
        r#"function r(): S { const o: S = {}; o["c"] = "x"; return o; }"#,
        r#"function r(): S { const o: S = { c: "x" }; o["d"] = "y"; return o; }"#,
        r#"function r(): S { const o: S = { ...kept }; delete o["c"]; return o; }"#,
        r#"function r(): S { const o: S = {}; for (const k in kept) o[k] = kept[k]; return o; }"#,
    ] {
        assert_eq!(result_views(decls, read), 0, "{decls}");
    }
    let given = "function r(): S { return kept; }";
    for body in [
        r#"const w: W = r(); w["n"] = 1; console.log(w["c"]);"#,
        r#"const w: W = r(); w["n"] = undefined; console.log(w["c"]);"#,
        r#"const w: W = r(); console.log(w["c"]);"#,
    ] {
        assert_eq!(result_views(given, body), 0, "{body}");
    }
}

#[test]
fn a_record_filled_in_a_closure_that_ends_with_its_call_is_new() {
    let read = r#"const w: W = r(); kept["c"] = "b"; console.log(w["c"]);"#;
    let ks = r#"const ks = ["a", "c"];"#;
    let fresh = [
        r#"function r(): S { const o: S = {}; ks.forEach((k) => { o[k] = "x"; }); return o; }"#,
        r#"function r(): S { const o: S = {}; ks.map((k) => { o[k] = "x"; return 1; }); return o; }"#,
        r#"function r(): S { const o: S = {}; new Set(ks).forEach((k) => { o[k] = "x"; }); return o; }"#,
        r#"function run(f: () => void): void { f(); }
           function r(): S { const o: S = {}; run(() => { run(() => { o["c"] = "x"; }); }); return o; }"#,
        r#"function r(): S { return ks.reduce((o, k) => { o[k] = "x"; return o; }, {} as S); }"#,
        r#"function r(): S { return ks.reduceRight((o, k) => ({ ...o, [k]: "x" }), {} as S); }"#,
        r#"function r(): S { const o: S = {}; if (!("c" in o)) o["n"] = Object.keys(o).join(); return o; }"#,
    ];
    for decls in fresh {
        assert_eq!(result_views(&format!("{ks}\n{decls}"), read), 0, "{decls}");
    }
    let held = [
        r#"const all: (() => void)[] = []; function keep(f: () => void): void { all.push(f); }
           function r(): S { const o: S = {}; keep(() => { o["c"] = "x"; }); return o; }"#,
        r#"const all: (() => void)[] = [];
           function keep(f: () => void, n: number): void { if (n > 0) keep(f, n - 1); else all.push(f); }
           function r(): S { const o: S = {}; keep(() => { o["c"] = "x"; }, 2); return o; }"#,
        "function r(): S { let o: S = {}; ks.forEach(() => { o = kept; }); return o; }",
        "const all: S[] = []; function r(): S { const o: S = {}; ks.forEach(() => { all.push(o); }); return o; }",
        r#"function r(): S { const o: S = {}; ks.forEach(async (k) => { await null; o[k] = "x"; }); return o; }"#,
        "function r(): S { return ks.reduce((o) => o, kept); }",
        "function r(): S { return ks.reduce(() => kept, {} as S); }",
    ];
    for decls in held {
        assert_eq!(result_views(&format!("{ks}\n{decls}"), read), 1, "{decls}");
    }
    // The same where the conversion is of the call itself.
    let fold = r#"const w: W = ks.reduce((o, k) => { o[k] = "x"; return o; }, {} as S); kept["c"] = "b"; console.log(w["c"]);"#;
    assert_eq!(result_views(ks, fold), 0);
}
