//! Proxy traps that throw (#1174): the traps of `ProxyHandler` are function types whose errors
//! are inferred from the closures stored into them, and an operation on `any` throws what the
//! `Proxy` method it runs on a proxy throws.

mod common;

use common::hir_walk::func;
use common::programs::{err_src, ok_src};
use velt_sema::hir::{Def, Program, TyId, TyKind};

const TRAPS: &str = "class TrapError extends Error {}
     function make(): any {
       return new Proxy({ a: 1 }, {
         get(t, k, r) { if (k === \"bad\") { throw new TrapError(\"get\"); } return Reflect.get(t, k, r); },
       });
     }";

#[test]
fn a_trap_that_throws_is_accepted_and_the_reads_throw_its_error() {
    let p = ok_src(&format!(
        "{TRAPS}
         function read(p: any): number {{ return p.a as number; }}
         function main() {{ const p = make(); try {{ console.log(read(p)); }} catch (e) {{ console.log(e instanceof TrapError); }} }}"
    ));
    assert!(
        func(&p, "read").throws.is_some(),
        "a read runs the `get` trap"
    );
    // The `try` catches it: `main` throws nothing.
    assert!(func(&p, "main").throws.is_none());
}

#[test]
fn each_operation_throws_what_its_own_trap_throws() {
    let p = ok_src(
        "class HasError extends Error {}
         function make(): any {
           return new Proxy({ a: 1 }, {
             has(t, k) { if (k === \"bad\") { throw new HasError(\"has\"); } return Reflect.has(t, k); },
           });
         }
         function test(p: any): boolean { return \"a\" in p; }
         function read(p: any): number { return p.a as number; }
         function main() { const p = make(); try { console.log(test(p), read(p)); } catch (e) {} }",
    );
    assert!(
        func(&p, "test").throws.is_some(),
        "`in` runs the `has` trap"
    );
    assert!(
        func(&p, "read").throws.is_none(),
        "a read runs no `has` trap"
    );
}

#[test]
fn a_throws_clause_must_allow_a_traps_error() {
    let r = err_src(&format!(
        "{TRAPS}
         function read(p: any): number throws RangeError {{ return p.a as number; }}
         function main() {{ try {{ console.log(read(make())); }} catch (e) {{}} }}"
    ));
    assert!(r.contains("TrapError"), "{r}");
}

#[test]
fn without_a_throwing_trap_operations_on_any_throw_nothing() {
    let p = ok_src(
        "function make(): any { return new Proxy({ a: 1 }, { get(t, k, r) { return Reflect.get(t, k, r); } }); }
         function read(p: any): number { return p.a as number; }
         function main() { console.log(read(make())); }",
    );
    assert!(func(&p, "read").throws.is_none());
}

/// A typed proxy whose `get` trap throws, and a typed field read of what may be one (#4396).
const TYPED: &str = "class TrapError extends Error {}
     const state: { n: number } = new Proxy({ n: 1 }, {
       get(t: any, k: any, r: any): any { if (k === \"bad\") { throw new TrapError(\"get\"); } return Reflect.get(t, k, r); },
     });
     function read(x: { n: number }): number { return x.n; }";

#[test]
fn a_typed_proxys_field_reads_count_its_traps_errors_only_with_a_handler() {
    let p = ok_src(&format!(
        "{TYPED}
         function main() {{ try {{ console.log(read(state)); }} catch (e) {{ console.log(e instanceof TrapError); }} }}"
    ));
    assert!(
        func(&p, "read").throws.is_some(),
        "the read runs the `get` trap"
    );
    assert!(p.proxy_field_errors);
    // An empty handler has no trap to run: the reads compile as in a program without proxies.
    let p = ok_src(
        "const state: { n: number } = new Proxy({ n: 1 }, {});
         function read(x: { n: number }): number { return x.n; }
         function main() { console.log(read(state)); }",
    );
    assert!(func(&p, "read").throws.is_none());
    assert!(!p.proxy_field_errors);
}

#[test]
fn a_write_throws_a_refusal_only_where_a_trap_may_answer_false() {
    // Traps whose every `return` is `true` refuse nothing (#5474): their program's writes compile
    // as before. A function in the trap has returns of its own.
    let make = |set: &str| {
        format!(
            "const state: {{ n: number }} = new Proxy({{ n: 1 }}, {{ {set} }});
             function write(x: {{ n: number }}): void {{ x.n = 2; }}
             function main() {{ try {{ write(state); }} catch (e) {{ console.log(\"caught\"); }} }}"
        )
    };
    for (set, throws) in [
        ("set(t: any, k: any, v: any): boolean { t[k] = v; return true; }", false),
        ("set: (t: any, k: any, v: any): boolean => true", false),
        ("set(t: any, k: any, v: any): boolean { const f = () => { return false; }; f(); return true; }", false),
        ("set(t: any, k: any, v: any): boolean { return false; }", true),
        ("set(t: any, k: any, v: any): boolean { if (k === \"n\") return true; return Reflect.set(t, k, v); }", true),
        ("set: (t: any, k: any, v: any): boolean => k !== \"n\"", true),
        ("deleteProperty(t: any, k: any): boolean { return false; }", false),
    ] {
        let p = ok_src(&make(set));
        assert_eq!(func(&p, "write").throws.is_some(), throws, "{set}");
    }
}

#[test]
fn a_refused_comparator_held_in_a_const_keeps_the_other_reads_errors() {
    // A comparator reading fields, held as a `const` arrow, a `const` function expression and an
    // alias of a named function, refused as a `sort` comparator (a function type that allows no
    // throw): only its own reads lose their errors.
    for cmp in [
        "const byN = (a: { n: number }, b: { n: number }): number => a.n - b.n;",
        "const byN = function (a: { n: number }, b: { n: number }): number { return a.n - b.n; };",
        "function byM(a: { n: number }, b: { n: number }): number { return a.n - b.n; }\n const byN = byM;",
    ] {
        let p = ok_src(&format!(
            "{TYPED}
             {cmp}
             function main() {{
               const xs = [state, {{ n: 0 }}];
               xs.sort(byN);
               try {{ console.log(read(state)); }} catch (e) {{ console.log(e instanceof TrapError); }}
             }}"
        ));
        assert!(func(&p, "read").throws.is_some(), "{cmp}");
        assert!(p.proxy_field_errors, "{cmp}");
    }
}

#[test]
fn only_a_get_or_set_trap_makes_typed_field_reads_throw() {
    // q191: a handler with no `get` or `set` trap (an `apply` or a `has` trap only, written in
    // place or held in a `const`) leaves a typed field read throwing nothing, as without traps.
    let make = |handler: &str| {
        format!(
            "class TrapError extends Error {{}}
             class Item {{ name: string = \"i\"; }}
             const fn1 = (a: number): number => a;
             {handler}
             function read(it: Item): string {{ return it.name; }}
             function main() {{
               try {{ traced(1); }} catch (e) {{ console.log(e instanceof TrapError); }}
               try {{ console.log(read(new Item())); }} catch (e) {{ console.log(e instanceof TrapError); }}
             }}"
        )
    };
    let apply = "apply(t: any, th: any, args: any[]): any { throw new TrapError(\"t\"); }";
    let has = "has(t: any, k: any): boolean { throw new TrapError(\"t\"); }";
    let get = "get(t: any, k: any, r: any): any { throw new TrapError(\"t\"); }";
    for (handler, counts) in [
        (format!("const traced: any = new Proxy(fn1, {{ {apply} }});"), false),
        (format!("const traced: any = new Proxy(fn1, {{ {has} }});"), false),
        (format!("const h: ProxyHandler<any> = {{ {apply} }};\n const traced: any = new Proxy(fn1, h);"), false),
        (format!("const traced: any = new Proxy(fn1, {{ {apply}, {get} }});"), true),
        (format!("const h: ProxyHandler<any> = {{ {get} }};\n const traced: any = new Proxy(fn1, h);"), true),
        (format!("const h: ProxyHandler<any> = {{ {apply} }};\n function arm() {{ h.get = (t: any, k: any, r: any): any => {{ throw new TrapError(\"t\"); }}; }}\n const traced: any = new Proxy(fn1, h);"), true),
        // A handler reassigned as a whole holds what each assignment gives it.
        (format!("let h: ProxyHandler<any> = {{ {apply} }};\n function arm() {{ h = {{ {get} }}; }}\n const traced: any = new Proxy(fn1, h);"), true),
        (format!("let h: ProxyHandler<any> = {{ {apply} }};\n function arm() {{ h = {{ {has} }}; }}\n const traced: any = new Proxy(fn1, h);"), false),
        (format!("let h: ProxyHandler<any> = {{ {apply} }};\n function arm() {{ [h] = [{{ {get} }}]; }}\n const traced: any = new Proxy(fn1, h);"), true),
        (format!("let h: ProxyHandler<any> = {{ {apply} }};\n function arm() {{ ({{ h }} = {{ h: {{ {get} }} }}); }}\n const traced: any = new Proxy(fn1, h);"), true),
    ] {
        let p = ok_src(&make(&handler));
        assert_eq!(func(&p, "read").throws.is_some(), counts, "{handler}");
        assert_eq!(p.proxy_field_errors, counts, "{handler}");
    }
}

#[test]
fn a_refused_comparator_passed_any_way_keeps_the_other_reads_errors() {
    // A comparator reading fields reaches `sort` (a function type that allows no throw) through
    // a wrapper, a parameter, a `let`, a conditional, a property, an element or a call: only the
    // functions passed as values and those they name lose their errors (`throws::proxy_field_fns`),
    // and `read`, called in a `try` elsewhere, keeps its error. Each shape alone.
    let cmp = "function byN(a: { n: number }, b: { n: number }): number { return a.n - b.n; }
               class C { by(a: { n: number }, b: { n: number }): number { return b.n - a.n; } }
               function sortWith(xs: { n: number }[], f: (a: { n: number }, b: { n: number }) => number): void { xs.sort(f); }
               function sortBy<T>(xs: T[], f: (a: T, b: T) => number): void { xs.sort(f); }";
    for sort in [
        "xs.sort((a, b) => byN(a, b));",
        "const c = new C(); xs.sort((a, b) => c.by(a, b));",
        "sortWith(xs, byN);",
        "sortBy(xs, byN);",
        "let f = byN; xs.sort(f);",
        "xs.sort(xs.length > 5 ? byN : byN);",
        "const t = { byN: byN }; xs.sort(t.byN);",
        "const l = [byN]; xs.sort(l[0]);",
        "xs.sort((() => byN)());",
    ] {
        let p = ok_src(&format!(
            "{TYPED}
             {cmp}
             function main() {{
               const xs = [state, {{ n: 0 }}];
               {sort}
               try {{ console.log(read(state)); }} catch (e) {{ console.log(e instanceof TrapError); }}
               xs.forEach((x) => {{ try {{ console.log(x.n); }} catch (e) {{ console.log(e instanceof TrapError); }} }});
             }}"
        ));
        assert!(func(&p, "read").throws.is_some(), "{sort}");
        assert!(p.proxy_field_errors, "{sort}");
    }
}

/// A proxy viewed as a record, with a handler holding `trap`, and each of `ops` of it in a
/// function of its own (`op0`, …). It imports the hooks the driver's loader adds for a program that
/// names `Proxy`.
fn record_program(trap: &str, ops: &[&str]) -> velt_sema::hir::Program {
    let numbered = || ops.iter().enumerate();
    let fns: String = numbered()
        .map(|(i, op)| format!("function op{i}(r: Rec, k: string): void {{ {op} }}\n"))
        .collect();
    let calls: String = numbered()
        .map(|(i, _)| format!("op{i}(make() as Rec, \"a\");"))
        .collect();
    ok_src(&format!(
        "import \"velt/lang/hooks/proxy_record\";
         import \"velt/lang/hooks/proxy_json\";
         class TrapError extends Error {{}}
         type Rec = Record<string, number>;
         function make(): any {{ return new Proxy({{ a: 1 }}, {{ {trap} }}); }}
         {fns}
         function main() {{ try {{ {calls} }} catch (e) {{ console.log(e instanceof TrapError); }} }}"
    ))
}

/// Is the error type `t` the program's `TrapError`, or a union with it?
fn holds_trap_error(p: &Program, t: TyId) -> bool {
    let TyKind::Adt(d, _) = p.types.kind(t) else {
        return false;
    };
    match p.def(*d) {
        Def::Adt(a) => a.name.ends_with("TrapError"),
        Def::Enum(e) => {
            (e.variants.iter()).any(|v| v.payload.iter().any(|&t| holds_trap_error(p, t)))
        }
        _ => false,
    }
}

#[test]
fn a_record_operation_throws_what_the_trap_it_runs_throws() {
    let get = "get(t: any, k: any, r: any): any { throw new TrapError(\"t\"); }";
    let set = "set(t: any, k: any, v: any): boolean { throw new TrapError(\"t\"); }";
    let has = "has(t: any, k: any): boolean { throw new TrapError(\"t\"); }";
    let delete = "deleteProperty(t: any, k: any): boolean { throw new TrapError(\"t\"); }";
    let keys = "ownKeys(t: any): (string | symbol)[] { throw new TrapError(\"t\"); }";
    let own = "getOwnPropertyDescriptor(t: any, k: any): any { throw new TrapError(\"t\"); }";
    // Each operation, and the traps it runs.
    let cases = [
        ("console.log(r[k]);", vec![get]),
        ("r[k] = 1;", vec![set, own]),
        ("console.log(k in r);", vec![has]),
        ("console.log(Object.hasOwn(r, k));", vec![own]),
        ("delete r[k];", vec![delete]),
        ("console.log(Object.keys(r).length);", vec![keys, own]),
        (
            "console.log(Object.values(r).length);",
            vec![keys, own, get],
        ),
        (
            "console.log(Object.entries(r).length);",
            vec![keys, own, get],
        ),
        (
            "const c: Rec = { ...r }; console.log(c.a);",
            vec![keys, own, get],
        ),
        ("for (const x in r) { console.log(x); }", vec![keys, own]),
        ("console.log(JSON.stringify(r));", vec![keys, own, get]),
        ("console.log(JSON.stringify(k));", vec![]),
    ];
    let ops = cases.each_ref().map(|(op, _)| *op);
    // A trap that throws nothing: nothing to throw.
    let quiet = "get(t: any, k: any, r: any): any { return 1; }";
    for trap in [get, set, has, delete, keys, own, quiet] {
        let p = record_program(trap, &ops);
        for (i, (op, runs)) in cases.iter().enumerate() {
            let throws = func(&p, &format!("op{i}")).throws;
            // A write and a delete may be refused by the object a record views, too: a `TypeError`
            // (#6523), alone or beside the trap's.
            let throws = throws.is_some_and(|t| holds_trap_error(&p, t));
            assert_eq!(throws, runs.contains(&trap), "{op} with {trap}");
        }
    }
}

#[test]
fn a_narrower_throws_clause_turns_off_only_its_own_functions_reads() {
    let p = ok_src(
        "class TrapError extends Error {}
         class Mine extends Error {}
         type Rec = Record<string, number>;
         function make(): any { return new Proxy({ a: 1 }, { get(t: any, k: any, r: any): any { throw new TrapError(\"t\"); } }); }
         function narrow(r: Rec): number throws Mine { if (r.a == 7) { throw new Mine(\"m\"); } return 1; }
         function read(r: Rec): number { return r.a; }
         function main() {
           const r = make() as Rec;
           try { console.log(narrow({ a: 7 })); } catch (e) { console.log(e.message); }
           try { console.log(read(r)); } catch (e) { console.log(e instanceof TrapError); }
         }",
    );
    assert!(func(&p, "read").throws.is_some());
    assert!(p.proxy_field_errors);
}
