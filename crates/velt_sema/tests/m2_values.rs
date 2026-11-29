//! M2 values and control: arrays, `T | null` (narrowing, `??`, `?.`), closures, errors
//! (`throw`/`try`/`Result`/`?`), printing.

mod common;

use common::hir_walk::{calls, exprs, func};
use common::programs::{err_src, ok_src};
use velt_sema::hir::{
    Callee, Def, ExprKind as E, Intrinsic, PassMode, PatKind, StmtKind, TyKind, UseMode,
};

// ───────────────────────────── arrays ─────────────────────────────

#[test]
fn array_literals_index_and_intrinsics() {
    let p = ok_src(
        "function main() { let xs = [1, 2]; xs.push(3); xs[0] = 5; const n = xs.pop(); const i: i64 = 1; console.log(xs[i], xs.length, n ?? 0); }",
    );
    let main = func(&p, "main");
    assert!(exprs(main)
        .iter()
        .any(|e| matches!(&e.kind, E::Index { index, .. } if matches!(index.kind, E::Cast(_)))));
    let r = err_src("function main() { const xs = []; }");
    assert!(r.contains("cannot infer the element type of `[]`"), "{r}");
    let r = err_src("function main() { const xs: number[] = [1, \"a\"]; }");
    assert!(r.contains("mismatched types"), "{r}");
    let r = err_src("function main() { const xs = [1]; xs[\"a\"]; }");
    assert!(r.contains("array index must be an integer"), "{r}");
}

#[test]
fn for_of_borrows_or_copies_elements() {
    let p = ok_src(
        "function main() { const xs = [\"a\"]; for (const s of xs) { console.log(s); } for (const n of [1, 2]) { console.log(n); } }",
    );
    let main = func(&p, "main");
    let binds: Vec<UseMode> = main
        .body
        .block
        .stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::ForOf { binding, .. } => match binding.kind {
                PatKind::Binding(_, m) => Some(m),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(binds, vec![UseMode::Borrow, UseMode::Copy]);
    let r = err_src("function main() { const xs = [\"a\"]; for (const s of xs) { s = \"b\"; } }");
    assert!(r.contains("cannot assign to `s`"), "{r}");
    let r = err_src("function main() { for (const s of 5) { } }");
    assert!(
        r.contains("cannot iterate over a value of type `f64`"),
        "{r}"
    );
}

#[test]
fn for_of_over_a_map_iterates_entries() {
    // Over a map variable or a call's result: the live cursor loop (`body/for_map.rs`, #877);
    // over a `new` map: the array of its entries.
    let p = ok_src(
        "function make(): Map<string, i64> { return new Map<string, i64>(); }
         function live() { const m = new Map<string, i64>(); for (const [k, v] of m) { console.log(k, v); } }
         function called() { for (const [k, v] of make()) { console.log(k, v); } }
         function temp() { for (const [k, v] of new Map<string, i64>()) { console.log(k, v); } }
         function main() { live(); called(); temp(); }",
    );
    let method = |name: &str| {
        p.defs
            .iter()
            .position(|d| matches!(d, Def::Fn(f) if f.name.ends_with(name)))
            .unwrap()
    };
    let calls_method = |f: &str, name: &str| {
        let m = method(name);
        calls(func(&p, f))
            .iter()
            .any(|(c, _)| matches!(c, Callee::Def(d, _) if d.0 as usize == m))
    };
    assert!(calls_method(
        "live",
        concat!("Map.", velt_common::std_key!(map_advance))
    ));
    assert!(calls_method(
        "live",
        concat!("Map.", velt_common::std_key!(map_entry_at))
    ));
    assert!(!calls_method("live", "Map.entries"));
    assert!(calls_method(
        "called",
        concat!("Map.", velt_common::std_key!(map_advance))
    ));
    assert!(!calls_method("called", "Map.entries"));
    assert!(calls_method("temp", "Map.entries"));
}

#[test]
fn a_loop_over_a_held_iterator_walks_its_map() {
    // `const it = m.keys()` on a map that cannot change: the loop walks `m` on the iterator's
    // cursor, each step through the iterator's `[MAP_STEP]` (`body/for_map.rs`); when nothing
    // else names `it`, on a cursor of its own as a loop over `m.keys()` does; on a `let` map, or
    // over a `let` iterator, it walks the iterator.
    let p = ok_src(
        "function held() { const m = new Map<string, i64>(); const it = m.keys(); it.next(); for (const k of it) { console.log(k); } }
         function only() { const m = new Map<string, i64>(); const it = m.keys(); for (const k of it) { console.log(k); } }
         function letMap() { let m = new Map<string, i64>(); const it = m.values(); m = new Map<string, i64>(); for (const v of it) { console.log(v); } }
         function letIt() { const m = new Map<string, i64>(); let it = m.entries(); for (const [k, v] of it) { console.log(k, v); } }
         function main() { held(); only(); letMap(); letIt(); }",
    );
    let method = |name: &str| {
        p.defs
            .iter()
            .position(|d| matches!(d, Def::Fn(f) if f.name.ends_with(name)))
            .unwrap()
    };
    let calls_method = |f: &str, name: &str| {
        let m = method(name);
        calls(func(&p, f))
            .iter()
            .any(|(c, _)| matches!(c, Callee::Def(d, _) if d.0 as usize == m))
    };
    let step = concat!("MapIterator.", velt_common::std_key!(map_step));
    let walk = concat!("MapIterator.", velt_common::std_key!(map_advance));
    let map = concat!("Map.", velt_common::std_key!(map_advance));
    assert!(calls_method("held", step));
    assert!(calls_method("held", map));
    assert!(calls_method(
        "held",
        concat!("Map.", velt_common::std_key!(map_key_at))
    ));
    assert!(!calls_method("held", walk));
    assert!(calls_method("only", map));
    assert!(calls_method(
        "only",
        concat!("Map.", velt_common::std_key!(map_cursor))
    ));
    assert!(!calls_method("only", step));
    assert!(!calls_method("only", walk));
    for f in ["letMap", "letIt"] {
        assert!(calls_method(f, walk), "{f}");
        assert!(!calls_method(f, step), "{f}");
    }
}

#[test]
fn array_methods_from_the_prelude() {
    ok_src(
        "function main() { const xs = [3, 1, 2]; let ys = xs.map((x) => x * 2).filter((x) => x > 2); ys.sort(); console.log(ys.indexOf(4), xs.includes(9), [\"a\", \"b\"].join(\"-\"), xs.slice(1).length, xs.reduce((a, x) => a + x, 0)); }",
    );
    let r = err_src("function main() { const xs = [[1]]; xs.sort(); }");
    assert!(
        r.contains("method `sort` takes 1 argument but 0 arguments were supplied"),
        "{r}"
    );
}

// ───────────────────────────── T | null ─────────────────────────────

#[test]
fn null_and_wrap_some() {
    let p = ok_src("function f(b: bool): string | null { if (b) return \"x\"; return null; } function main() { const x: i64 | null = 5; console.log(f(true), x); }");
    assert!(exprs(func(&p, "f"))
        .iter()
        .any(|e| matches!(e.kind, E::WrapSome(_))));
    assert!(exprs(func(&p, "f"))
        .iter()
        .any(|e| matches!(e.kind, E::Lit(velt_sema::hir::Lit::Null))));
    let r = err_src("function main() { let x = null; }");
    assert!(r.contains("cannot infer the type of `null`"), "{r}");
    let r = err_src("function main() { const x: i64 = null; }");
    assert!(
        r.contains("mismatched types") && r.contains("found null"),
        "{r}"
    );
}

#[test]
fn narrowing_by_null_tests() {
    let p = ok_src(
        "function f(x: i64 | null): i64 { if (x == null) return 0; return x + 1; }
         function g(x: i64 | null): i64 { if (x != null && x > 2) { return x; } return x != null ? x : 0; }
         function h(s: string | null): number { while (s != null) { return s.length; } return 0; }
         function main() { console.log(f(1), g(null), h(\"a\")); }",
    );
    for name in ["f", "g", "h"] {
        assert!(
            exprs(func(&p, name))
                .iter()
                .any(|e| matches!(e.kind, E::UnwrapSome(..))),
            "{name}"
        );
    }
    let r = err_src("function f(x: i64 | null): i64 { return x + 1; } function main() {}");
    assert!(r.contains("an operand may be `null`"), "{r}");
    let r = err_src("function f(x: string | null): usize { return x.length; } function main() {}");
    assert!(r.contains("may be null"), "{r}");
    let r = err_src("function f(x: i64 | null): i64 { if (x != null) { x = null; return x; } return 0; } function main() {}");
    assert!(
        r.contains("mismatched types"),
        "narrowing ends at reassignment: {r}"
    );
}

#[test]
fn nullish_and_optional_chaining() {
    let p = ok_src(
        "class N { v: i64 = 1; next: N | null = null; get(): i64 { return this.v; } }
         function main() { const n = new N() as N | null; console.log(n?.v ?? 0, n?.get(), n?.next?.v ?? -1); const xs = [1] as i64[] | null; console.log(xs?.[0]); }",
    );
    let main = func(&p, "main");
    let matches = exprs(main)
        .iter()
        .filter(|e| matches!(e.kind, E::Match { .. }))
        .count();
    assert!(matches >= 6, "{matches}");
    // On a value that is never null, as in TS: the value itself, and `false` (#1203).
    ok_src("function main() { const x = 5; console.log(x ?? 1, x == null, x != undefined); }");
}

#[test]
fn result_ok_and_err_are_unknown_names() {
    let r = err_src("function b(): Result<i64, string> { return 1; } function main() {}");
    assert!(r.contains("`Result`"), "{r}");
    for call in ["Ok(1)", "Err(1)"] {
        let r = err_src(&format!("function main() {{ const r = {call}; }}"));
        assert!(r.contains("cannot find"), "{r}");
    }
}

// ───────────────────────────── closures ─────────────────────────────

#[test]
fn closures_infer_params_and_returns() {
    let p = ok_src(
        "function apply(f: (x: i64) => i64, v: i64): i64 { return f(v); }
         function main() { const inc = (x: i64) => x + 1; console.log(apply(inc, 1), apply((x) => { return x * 2; }, 2), ((y: i64) => y)(3)); }",
    );
    let closures: Vec<_> = p
        .defs
        .iter()
        .filter_map(|d| match d {
            Def::Fn(f) if f.name.starts_with("main::{closure#") => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(closures.len(), 3);
    let r = err_src("function main() { const f = (x) => x; }");
    assert!(
        r.contains("type annotations needed for parameter `x`"),
        "{r}"
    );
    let r = err_src("function apply(f: (x: i64) => i64): i64 { return f(1); } function main() { apply((x) => \"s\"); }");
    assert!(r.contains("mismatched types"), "{r}");
}

#[test]
fn closure_capture_rules() {
    let r = err_src("function main() { const total = 0; [1].forEach((x) => { total += x; }); }");
    assert!(r.contains("cannot assign twice to const `total`"), "{r}");
    // A closure modifying a param makes the param modified (inferred `BorrowMut`).
    let p = ok_src(
        "function f(n: number[]) { [1].forEach((x) => { n.push(x); }); } function main() { f([]); }",
    );
    assert_eq!(func(&p, "f").params[0].mode, PassMode::BorrowMut);
    let p = ok_src(
        "class C { n: number = 0; bump() { [1, 2].forEach((x) => { this.n += x; }); } } function main() { let c = new C(); c.bump(); }",
    );
    let bump = func(&p, "C.bump");
    let closure = p
        .defs
        .iter()
        .find_map(|d| match d {
            Def::Fn(f) if f.name == "C.bump::{closure#0}" => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!(closure.captures[0].mode, PassMode::BorrowMut);
    assert_eq!(
        bump.body.locals[closure.captures[0].outer.0 as usize].name,
        "this"
    );
    assert_eq!(bump.params[0].mode, PassMode::BorrowMut);
}

#[test]
fn nested_closures_capture_through_the_middle() {
    let p = ok_src(
        "function main() { let t = 0; [1].forEach((x) => { [2].forEach((y) => { t += x + y; }); }); console.log(t); }",
    );
    let inner = p
        .defs
        .iter()
        .find_map(|d| match d {
            Def::Fn(f) if f.name == "main::{closure#1}" => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!(inner.captures.len(), 2);
    let outer = p
        .defs
        .iter()
        .find_map(|d| match d {
            Def::Fn(f) if f.name == "main::{closure#0}" => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        outer.captures.len(),
        1,
        "the middle closure captures `t` for the inner one"
    );
    assert_eq!(outer.captures[0].mode, PassMode::BorrowMut);
}

#[test]
fn named_functions_as_values() {
    let p = ok_src(
        "function dbl(x: i64): i64 { return x * 2; } function show<T>(x: T): string { return `${x}`; }
         function main() { const f = dbl; const g: (x: string) => string = show; const ones: i64[] = [1]; console.log(ones.map(dbl).length, f(2), g(\"a\")); }",
    );
    assert!(exprs(func(&p, "main"))
        .iter()
        .any(|e| matches!(e.kind, E::FnRef(..))));
}

// ───────────────────────────── errors ─────────────────────────────

#[test]
fn throws_are_inferred_and_propagate() {
    let p = ok_src(
        "class E { message: string = \"e\"; }
         function a(): i64 { throw new E(); }
         function b(): i64 { return a() + 1; }
         function c(): i64 { try { return b(); } catch (e) { console.log(e.message); return 0; } }
         function main() { console.log(c()); }",
    );
    assert!(func(&p, "a").throws.is_some());
    assert!(func(&p, "b").throws.is_some());
    assert!(func(&p, "c").throws.is_none(), "caught");
    assert!(func(&p, "main").throws.is_none());
}

#[test]
fn catch_type_is_the_union_of_thrown_types() {
    let p = ok_src(
        "class B { message: string = \"b\"; } class X extends B {} class Y extends B {}
         function f(n: i64): i64 { if (n > 0) throw new X(); throw new Y(); }
         function main() { try { f(1); } catch (e) { if (e instanceof X) { console.log(e.message); } } }",
    );
    let main = func(&p, "main");
    let caught = main
        .body
        .block
        .stmts
        .iter()
        .find_map(|s| match &s.kind {
            StmtKind::Try {
                catch: Some((Some(l), _)),
                ..
            } => Some(main.body.locals[l.0 as usize].ty),
            _ => None,
        })
        .expect("catch local");
    assert!(
        matches!(p.types.kind(caught), TyKind::Adt(d, _) if matches!(p.def(*d), Def::Enum(e) if e.is_union && e.variants.len() == 2)),
        "`X | Y`"
    );
    let p = ok_src(
        "function f(n: i64): i64 { if (n > 0) throw \"s\"; throw 5; }
         function main() { try { f(1); } catch (e) { if (typeof e === \"string\") { console.log(e); } else { console.log(e + 1); } } }",
    );
    assert!(func(&p, "main").throws.is_none());
}

#[test]
fn closures_and_function_values_carry_error_types() {
    let p = ok_src(
        "function f(): i64 { throw \"x\"; } function main() { [1].forEach((x) => { f(); }); }",
    );
    assert!(func(&p, "main").throws.is_some(), "forEach rethrows");
    let p = ok_src("function main() { const f = () => { throw \"x\"; }; try { f(); } catch (e) { console.log(e); } }");
    assert!(func(&p, "main").throws.is_none());
    let p =
        ok_src("function f(x: i64): i64 { throw \"x\"; } function main() { const g = f; g(1); }");
    assert!(func(&p, "main").throws.is_some());
    // A function type written without `throws` throws what is stored into it (#1154).
    let p = ok_src(
        "class A extends Error {} function run(f: () => void) { f(); }
         function main() { run(() => { throw new A(\"x\"); }); }",
    );
    assert!(
        func(&p, "run").throws.is_some(),
        "a call through `f` throws"
    );
    assert!(func(&p, "main").throws.is_some());
    let p = ok_src(
        "function run(f: () => void) { f(); } function main() { run(() => { console.log(1); }); }",
    );
    assert!(func(&p, "run").throws.is_none(), "nothing stored throws");
    // Per site: a function type of the same shape written elsewhere throws nothing more, and
    // the errors follow the values stored from one site into another.
    let p = ok_src(
        "class A extends Error {}
         class Box { cb: () => void; constructor(cb: () => void) { this.cb = cb; } }
         function run(f: () => void) { const b = new Box(f); b.cb(); }
         function other(g: () => void) { g(); }
         function main() { run(() => { throw new A(\"x\"); }); other(() => {}); }",
    );
    assert!(func(&p, "run").throws.is_some(), "through the field");
    assert!(func(&p, "other").throws.is_none(), "another site");
    // Any thrown value is inferred, as in JavaScript: a thrown string too.
    let p = ok_src(
        "function run(f: () => void) { f(); } function main() { run(() => { throw \"x\"; }); }",
    );
    assert!(
        func(&p, "run").throws.is_some(),
        "a call through `f` throws the string"
    );
    // The errors come through other function types and through untyped `let`s.
    let p = ok_src(
        "class A extends Error {}
         let s1: (n: i64) => i64 = (n) => n;
         let s0: (s: string) => i64 = (s) => s1(1);
         function main() {
           let f = () => {};
           f = () => { throw new A(\"x\"); };
           s1 = (n) => { throw new A(\"y\"); };
           try { f(); s0(\"a\"); } catch (e) {}
         }",
    );
    assert!(func(&p, "main").throws.is_none(), "caught");
    // Diagnostics show such a type as written, without what it may throw.
    let r =
        err_src("function main() { let g: (n: i64) => void = (n) => {}; const s: string = g; }");
    assert!(r.contains("found (i64) => void"), "{r}");
    assert!(!r.contains("throws"), "{r}");
    // A written `throws` clause still bounds what may be stored.
    let r = err_src(
        "class A extends Error {} function run(f: () => void throws A) { f(); }
         function main() { try { run(() => { throw \"x\"; }); } catch (e) {} }",
    );
    assert!(
        r.contains("but the function type it is used as allows only `A`"),
        "{r}"
    );
}

#[test]
fn try_finally_without_catch_propagates() {
    let p = ok_src("function f(): i64 { throw \"x\"; } function g(): i64 { try { return f(); } finally { console.log(1); } } function main() { try { g(); } catch (e) { console.log(e); } }");
    assert!(func(&p, "g").throws.is_some());
}

#[test]
fn throws_clauses_bound_the_body() {
    let p = ok_src(
        "class A { message: string = \"a\"; } class B extends A {}
         function f(x: i64): i64 throws A { if (x < 0) throw new B(); return x; }
         function main() { try { f(1); } catch (e) { console.log(e.message); } }",
    );
    assert!(func(&p, "f").throws.is_some());
    let r = err_src(
        "class A { message: string = \"a\"; }
         function f(x: i64): i64 throws A { if (x < 0) throw \"neg\"; return x; } function main() {}",
    );
    assert!(
        r.contains("`f` throws `string`, which its `throws` clause does not allow"),
        "{r}"
    );
}

// ───────────────────────────── printing & templates ─────────────────────────────

#[test]
fn printing_and_formatting() {
    let p = ok_src(
        "struct P { x: i64; } enum C { R } function main() { const xs = [1]; const o: i64 | null = null; console.log(xs, ({ x: 1 } as P), C.R, o, `${xs} ${({ x: 2 } as P)}`); }",
    );
    assert!(calls(func(&p, "main"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::ToString))));
    let r = err_src("function main() { const f = (x: i64) => x; console.log(f); }");
    assert!(
        r.contains("cannot print a value of type `(i64) => i64`"),
        "{r}"
    );
    // An interface value is written as the object it holds, through `any` (`object_text`).
    ok_src("interface I { f(): i64; } struct S implements I { f(): i64 { return 1; } } function main() { const i: I = ({} as S); console.log(`${i}`, i, [i]); }");
    let r = err_src("interface I { f(): i64; } function main() { const g = (x: i64) => x; const p: [I, (x: i64) => i64] | null = null; console.log(`${g}`, p); }");
    assert!(
        r.contains("cannot format a value of type `(i64) => i64`"),
        "{r}"
    );
    assert!(r.contains("cannot print a value of type"), "{r}");
}

#[test]
fn constant_text_is_joined_at_compile_time() {
    // A module constant built from constant text is one literal, not a concatenation at each
    // use; text that is not constant is still joined at run time.
    let p = ok_src(
        "const BASE = \"SELECT a FROM t\"; const ONE = `${BASE} WHERE id = ?`; const TWO = ONE + \" LIMIT 1\"; function show(n: string) { console.log(TWO, `${BASE}${n}`); } function main() { show(\"x\"); }",
    );
    let init = p.defs.iter().find_map(|d| match d {
        Def::Global(g) if g.name == "TWO" => Some(&g.init),
        _ => None,
    });
    assert!(
        matches!(&init.map(|i| &i.kind), Some(E::Lit(velt_sema::hir::Lit::Str(s))) if s == "SELECT a FROM t WHERE id = ? LIMIT 1"),
        "{init:?}"
    );
    let concats = calls(func(&p, "show"))
        .iter()
        .filter(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::StrConcat)))
        .count();
    assert_eq!(concats, 1);
}

#[test]
fn shared_values() {
    let p = ok_src("function main() { const s = shared(\"x\"); }");
    assert!(calls(func(&p, "main"))
        .iter()
        .any(|(c, _)| matches!(c, Callee::Intrinsic(Intrinsic::SharedNew))));
}

#[test]
fn array_constructors() {
    common::programs::ok_src(
        "function main() { const z: f64[] = new Array<f64>(4).fill(0.0);
           const sq: number[] = Array.from({ length: 5 }, (_, i) => i * i); console.log(z, sq); }",
    );
    let r = common::programs::err_src("function main() { const a = new Array<i64>(3); }");
    assert!(
        r.contains("`new Array(n)` would hold `n` empty slots"),
        "{r}"
    );
}

#[test]
fn assignment_into_an_object_literal_its_right_hand_side_may_replace() {
    // #876: `p.inner` is stored inside `p`; `h` replaces it.
    let decls = "type Inner = { v: number; name: string }; type Outer = { inner: Inner };";
    let replaced = "const p: Outer = { inner: { v: 1, name: \"a\" } }; const h = (): number => { p.inner = { v: 2, name: \"b\" }; return 3; };";
    let r = err_src(&format!(
        "{decls} function main() {{ {replaced} p.inner.v = h(); console.log(p.inner.v); }}"
    ));
    assert!(
        r.contains("the right-hand side may replace `p.inner`"),
        "{r}"
    );
    assert!(r.contains("const v = h(); p.inner.v = v;"), "{r}");
    // Computing the value first, a right-hand side that only reads, and a call that replaces no
    // object of these types compile.
    ok_src(&format!(
        "{decls} function two(): number {{ return 2; }} function main() {{ {replaced} const v = h(); p.inner.v = v; p.inner.v = p.inner.v + 1; p.inner.v = two(); }}"
    ));
    // Another name refers to `p.inner`: the object is counted, and the write goes to the old one.
    ok_src(&format!(
        "{decls} function main() {{ {replaced} const keep = p.inner; p.inner.v = h(); console.log(keep.v); }}"
    ));
}

#[test]
fn typeof_of_a_function_generic_over_errors_only() {
    // Its function type leaves the errors out, as TypeScript declares it (`typeof setTimeout`).
    let p = ok_src(
        "class A extends Error {}
         function run<E>(f: () => void throws E): i64 { try { f(); } catch (e) {} return 1; }
         function main() {
           const n: ReturnType<typeof run> = run(() => { throw new A(\"x\"); });
           let t: ReturnType<typeof setTimeout> | null = null;
           t = setTimeout(() => { throw new A(\"y\"); }, 1);
           console.log(n);
         }",
    );
    assert!(
        func(&p, "main").throws.is_none(),
        "timer errors are uncaught"
    );
    // A generic function with a written result: its generic type, as in TypeScript (#2617).
    ok_src("function id<T>(x: T): T { return x; } function main() { const f: typeof id = id; console.log(f(1)); }");
    // With an inferred result its type needs the body: not supported yet.
    let r = err_src("function id<T>(x: T) { return x; } function main() { let f: typeof id; }");
    assert!(
        r.contains("of a generic function is not supported yet"),
        "{r}"
    );
}

#[test]
fn unknown_names_in_initializers_are_reported_once() {
    // An initializer of a function type outside a function body (a field, a module constant)
    // naming an unknown value: one report each, not one per check of the name.
    let r = err_src(
        "class K { h: () => void = nope; }
const m: () => number = nope2;
function main() {}",
    );
    assert_eq!(r.matches("cannot find `nope`").count(), 1, "{r}");
    assert_eq!(r.matches("cannot find `nope2`").count(), 1, "{r}");
}
