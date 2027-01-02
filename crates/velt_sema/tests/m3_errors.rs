//! M3/M4 semantic rules and their diagnostics: `await` placement, promise types, task safety,
//! shared state, throwing promises, JSON-serializable types, and argument move timing.

mod common;

use common::programs::{err_src, ok_src};

#[test]
fn await_needs_an_async_body_and_a_promise() {
    let r = err_src(
        "async function f(): Promise<i64> { return 1; }\nfunction main() { const x = await f(); }",
    );
    assert!(
        r.contains("`await` is only allowed inside async functions"),
        "{r}"
    );
    let r = err_src(
        "async function f(): Promise<i64> { return 1; }
         async function main() { [1].forEach((x) => { await f(); }); }",
    );
    assert!(
        r.contains("`await` is only allowed inside async functions"),
        "{r}"
    );
    // A value that is no promise is awaited as itself, and an `any` or `unknown` too, whether it
    // holds a promise or not (#924): no error; `await` still needs an async body.
    let r = err_src(
        "async function main() { const v: any = 1; const x = await v; }
         function g(u: unknown) { const y = await u; }",
    );
    assert!(!r.contains("`await` needs a promise"), "{r}");
    assert!(
        r.contains("`await` is only allowed inside async functions"),
        "{r}"
    );
}

#[test]
fn async_signatures() {
    let r = err_src("async function f(): i64 { return 1; }\nasync function main() {}");
    assert!(r.contains("must be `Promise<T>`"), "{r}");
    assert!(r.contains("Promise<i64>"), "{r}");
    let r = err_src("async function f(): Promise<i64> { return \"s\"; }\nasync function main() {}");
    assert!(r.contains("mismatched types"), "{r}");
    ok_src("async function f() {}\nasync function main(): Promise<i32> { await f(); return 0; }");
}

#[test]
fn async_methods_own_this() {
    ok_src(
        "class C { n: i64 = 1; async get(): Promise<i64> { return this.n; } }
         async function main() { const c = new C(); console.log(await c.get()); }",
    );
    // Semantics stage 2: the receiver is shared with the promise when it is used again.
    ok_src(
        "class C { n: i64 = 1; async get(): Promise<i64> { return this.n; } }
         async function main() { const c = new C(); await c.get(); await c.get(); }",
    );
}

#[test]
fn tasks_cannot_mutate_captured_variables() {
    let r = err_src(
        "async function main() { let total = 0; const t = spawn(async () => { total += 1; }); await t; }",
    );
    assert!(r.contains("spawned task"), "{r}");
    assert!(r.contains("shared"), "{r}");
    let r = err_src(
        "async function main() { let n = 0; await spawn(async () => { [1, 2].forEach((x) => { n += x; }); }); }",
    );
    assert!(r.contains("modifies captured `n`"), "{r}");
    ok_src(
        "async function main() { const n = shared(0); const m = n.clone(); await spawn(async () => { m.add(1); }); console.log(n.get()); }",
    );
}

#[test]
fn spawn_takes_a_promise_or_a_task_body() {
    let r = err_src("async function main() { spawn(1); }");
    assert!(r.contains("mismatched types"), "{r}");
    let r = err_src("async function main() { spawn((x: i64) => x); }");
    assert!(
        r.contains("`spawn` needs a promise or an async task body"),
        "{r}"
    );
}

#[test]
fn shared_atomics_are_for_64_bit_integers() {
    ok_src("function main() { const s = shared(0); s.set(5); console.log(s.add(2), s.get()); }");
    let r = err_src("function main() { const s = shared(\"x\"); s.add(1); }");
    assert!(r.contains("no method named `add`"), "{r}");
}

#[test]
fn mutex_with_gets_the_value_mutably_and_is_synchronous() {
    ok_src(
        "function main() { const m = new Mutex<i64[]>([]); m.with((v) => { v.push(1); }); console.log(m.with((v) => v.length)); }",
    );
    let r = err_src(
        "async function main() { const m = new Mutex<i64[]>([]); m.with(async (v) => { v.push(1); }); }",
    );
    assert!(r.contains("cannot be async"), "{r}");
    // A Mutex is never Copy: a second name shares the same mutex (semantics stage 2).
    ok_src("function main() { const m = new Mutex<i64>(1); const k = m; console.log(m.with((v) => v), k.with((v) => v)); }");
}

#[test]
fn awaiting_any_promise_rethrows_its_error() {
    let src = |body: &str| {
        format!(
            "class E extends Error {{}}
             async function f(): Promise<i64> {{ throw new E(\"e\"); }}
             async function main() {{ {body} }}"
        )
    };
    ok_src(&src(
        "try { await f(); } catch (e) { console.log(e.message); }",
    ));
    // Awaiting a stored or spawned promise rethrows.
    let p = ok_src(&src("const p = f(); await p; await spawn(f());"));
    assert!(common::hir_walk::func(&p, "main").throws.is_some());
    ok_src(&src(
        "try { await Promise.all([f(), f()]); } catch (e) { console.log(e.message); }",
    ));
    ok_src(&src("const p: Promise<i64> = f(); await p;"));
}

#[test]
fn json_types() {
    ok_src(
        "struct P { a: i64; b: string[]; c?: f64; }
         function main() { console.log(JSON.stringify(({ a: 1, b: [] } as P))); const q = JSON.parse<P>(\"{}\"); console.log(q.a); }",
    );
    // Maps with string keys are objects; tuples are fixed-length arrays.
    ok_src(
        "type D = { m: Map<string, i64[]>, t: [string, f64] };
         function main() { const d = JSON.parse<D>(\"{}\"); console.log(JSON.stringify(d)); }",
    );
    // What `JSON.stringify` cannot write and `JSON.parse` cannot decode is reported by their
    // generators, which a check without generators does not run:
    // tests/golden/lang/errors/json_stringify_unwritable.velt and json_parse_no_form.velt.
    // An unknown type is reported once, not again as having no JSON form.
    let r = err_src("type W = { s: Nope }; function main() { JSON.parse<W>(\"{}\"); }");
    assert!(!r.contains("JSON"), "{r}");
    // A `shared<T>` is written as its `T`, except an atomic `shared<int>` (the golden above).
    ok_src(
        "function send<T>(v: T): string { return JSON.stringify(v); }
         function main() { console.log(send(shared(1))); }",
    );
}

#[test]
fn moves_into_call_arguments_happen_at_the_call() {
    ok_src(
        "function main() {
           const counts = new Map<string, i64>();
           const word = \"a\";
           counts.set(word, (counts.get(word) ?? 0) + 1);
           console.log(counts.size);
         }",
    );
    ok_src(
        "struct P { s: string; n: number; }
         function main() { const s = \"ab\"; const p = ({ s: s, n: s.length } as P); console.log(p.n); }",
    );
    // Semantics stage 2: the first argument shares the array.
    ok_src(
        "function keep(a: i64[], b: i64[]): i64[][] { return [a, b]; }
         function main() { const s: i64[] = [1]; console.log(keep(s, s)); }",
    );
    ok_src(
        "function keep(a: i64[]): i64[][] { return [a]; }
         function both(a: i64[][], b: i64[][]): number { return a.length + b.length; }
         function main() { const s: i64[] = [1]; console.log(both(keep(s), keep(s))); }",
    );
    // The same with strings: the first argument is a copy.
    ok_src(
        "function keep(a: string, b: string): string[] { return [a, b]; }
         function main() { const s = \"x\"; console.log(keep(s, s)); }",
    );
}

#[test]
fn void_fields_hold_undefined_only() {
    ok_src(
        "struct B<T> { v: T; }
         function f() {}
         function main() { const b: B<void> = { v: f() }; const c: B<void> = { v: undefined }; }",
    );
    let r = err_src(
        "struct B<T> { v: T; }
         function main() { const b: B<void> = { v: 5 }; }",
    );
    assert!(r.contains("expected void, found"), "{r}");
}

#[test]
fn values_owning_resources_have_no_automatic_clone() {
    let r = err_src(
        "class H { h: u64 = 1; [Symbol.dispose]() {} }
         function main() { const a = new H(); const b = a.clone(); }",
    );
    assert!(r.contains("has no automatic `clone()`"), "{r}");
}

#[test]
fn with_summaries_reach_through_call_chains_declared_callers_first() {
    // Each function is declared before the one it calls, and `even` and `odd` call each other:
    // what `last` does (start a promise, store into its other argument) only reaches `first`
    // after several rounds of the summaries' fixpoint, each re-summarizing only the callers of
    // what changed.
    let src = |body: &str| {
        format!(
            "class Inner {{ n: i64 = 0; }}
             class Outer {{ n: i64 = 0; inner: Inner = new Inner(); }}
             function first(o: Outer, xs: Inner[]) {{ even(o, xs, 4); }}
             function even(o: Outer, xs: Inner[], k: i64) {{ if (k > 0) {{ odd(o, xs, k - 1); }} else {{ middle(o, xs); }} }}
             function odd(o: Outer, xs: Inner[], k: i64) {{ even(o, xs, k - 1); }}
             function middle(o: Outer, xs: Inner[]) {{ last(o, xs); }}
             function last(o: Outer, xs: Inner[]) {{ {body} }}
             async function bump(o: Outer): Promise<i64> {{ await yieldNow(); o.n += 1; return o.n; }}
             function main() {{
               const m = new Mutex<Outer>(new Outer());
               const out: Inner[] = [];
               m.with((v) => first(v, out));
               m.with((v) => {{ const ys: Inner[] = []; first(v, ys); }});
             }}"
        )
    };
    ok_src(&src("o.n += 1;"));
    let r = err_src(&src("const p = bump(o);"));
    assert!(
        r.contains("`first` starts a promise with the locked value"),
        "{r}"
    );
    // A store from the value into the outside array is transferred (copied), not an error.
    ok_src(&src("xs.push(o.inner);"));
    // (Not used again, `out` is taken along into the lock, and nothing leaves it.)
    let both = src("o.n += 1; xs.push(o.inner);");
    ok_src(&both);
    let used = "first(v, out)); console.log(out.length);";
    let r = err_src(&both.replace("first(v, out));", used));
    assert!(r.contains("also changes that argument"), "{r}");
}

#[test]
fn with_summaries_follow_a_self_recursive_call_that_swaps_its_arguments() {
    // `sw` makes a promise from its first parameter directly, and from its second only through
    // the recursive call that swaps them: that needs `sw` summarized again after its own
    // summary changed.
    let src = |call: &str| {
        format!(
            "class Outer {{ n: i64 = 0; }}
             async function bump(o: Outer): Promise<i64> {{ await yieldNow(); o.n += 1; return o.n; }}
             function sw(a: Outer, b: Outer, k: i64) {{
               if (k > 0) {{ sw(b, a, k - 1); }} else {{ const p = bump(a); }}
             }}
             function main() {{
               const m = new Mutex<Outer>(new Outer());
               const other = new Outer();
               m.with((v) => {call});
             }}"
        )
    };
    for call in ["sw(v, other, 0)", "sw(other, v, 1)"] {
        let r = err_src(&src(call));
        assert!(
            r.contains("`sw` starts a promise with the locked value"),
            "{call}: {r}"
        );
    }
}

/// Reading an error's `stack` modifies nothing, so the error and its stack can be arguments of
/// one call, as `console.error(err, err.stack)` is written everywhere (#3808: a stack cached on
/// its first read made the read a modification of the error, which the call then refused).
#[test]
fn an_errors_stack_is_read_beside_the_error() {
    ok_src(
        "function report(e: Error, stack: string | undefined): number { return (stack ?? \"\").length + e.message.length; }
         function main() {
           const e = new Error(\"m\");
           console.log(e, e.stack);
           console.error(e, e.stack);
           console.log(report(e, e.stack));
           const t = new TypeError(\"t\");
           console.log(t, t.stack);
         }",
    );
}
