//! Ownership in M2: parameter / receiver / binding ownership inference, moves out of borrowed
//! places, partial moves, closures moving their captures. Semantics stage 2: a non-Copy value
//! used again (or taken out of a borrowed place) is shared (`Intrinsic::Share`) instead of being
//! a "use of moved value"; only promises keep move errors.

mod common;

use common::hir_walk::{calls, exprs, func, uses_of};
use common::programs::ok_src;
use velt_sema::hir::{Callee, ExprKind as E, PassMode, UseMode};

#[test]
fn param_that_is_moved_from_becomes_owned_and_callers_move() {
    let p = ok_src(
        "function keep(s: string): string { return s; }
         function show(s: string) { console.log(s); }
         function main() { const a = `x${1}`; show(a); const b = keep(a); console.log(b); }",
    );
    assert_eq!(func(&p, "keep").params[0].mode, PassMode::Owned);
    assert_eq!(func(&p, "show").params[0].mode, PassMode::Borrow);
    assert_eq!(
        uses_of(func(&p, "main"), "a"),
        vec![UseMode::Borrow, UseMode::Move]
    );
}

#[test]
fn ownership_propagates_through_calls() {
    let p = ok_src(
        "function sink(s: string): string { return s; }
         function relay(s: string): string { return sink(s); }
         function main() { console.log(relay(\"x\")); }",
    );
    assert_eq!(func(&p, "relay").params[0].mode, PassMode::Owned);
}

/// Number of `Intrinsic::Share` calls in `f`.
fn shares(f: &velt_sema::hir::FnDef) -> usize {
    calls(f)
        .into_iter()
        .filter(|(c, _)| matches!(c, Callee::Intrinsic(velt_sema::hir::Intrinsic::Share)))
        .count()
}

#[test]
fn use_after_passing_to_owned_param_shares() {
    let p = ok_src(
        "function take(s: i64[]): i64[] { return s; }
         function main() { const a: i64[] = [1]; take(a); console.log(a); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    let p = ok_src(
        "function take(s: string): string { return s; }
         function main() { const a = `x${1}`; take(a); console.log(a); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    // A promise is shared too (#212).
    let p = ok_src(
        "async function f(): Promise<i64> { return 1; }
         function keep(p: Promise<i64>): Promise<i64> { return p; }
         async function main() { const a = f(); const b = keep(a); console.log(await a, await b); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
}

#[test]
fn modified_and_moved_params_are_owned() {
    let p = ok_src(
        "function f(xs: i64[]): i64[] { xs.push(1); return xs; }
         function main() { const a: i64[] = []; f(a); console.log(a); }",
    );
    assert_eq!(func(&p, "f").params[0].mode, PassMode::Owned);
    assert_eq!(shares(func(&p, "main")), 1);
}

#[test]
fn array_elements_and_for_of_bindings_are_shared() {
    let p = ok_src("function main() { const xs = [[1]]; let s = xs[0]; console.log(s); }");
    assert_eq!(shares(func(&p, "main")), 1);
    // A `const` refers to the element in place (`body::const_borrow`).
    let p = ok_src("function main() { const xs = [[1]]; const s = xs[0]; console.log(s); }");
    assert_eq!(shares(func(&p, "main")), 0);
    let p = ok_src(
        "function main() { const xs: i64[][] = [[1]]; const out: i64[][] = []; for (const s of xs) { out.push(s); } }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    ok_src("function main() { const xs: i64[][] = [[1]]; const out: i64[][] = []; for (const s of xs) { out.push(s.clone()); } }");
    ok_src("function main() { const xs = [\"a\"]; const s = xs[0]; const out: string[] = []; for (const t of xs) { out.push(t); } console.log(s, xs, out); }");
}

#[test]
fn a_push_keeps_a_const_of_a_class_element_borrowed() {
    // `queue.push(..)` adds an element and may move the others to a larger buffer, but releases
    // none: the `const` holds the element's object and stays a borrow (a BFS's `cur`).
    let bfs = "class N { d: i64 = 0; next: N[] = []; }
         function main() {
           const queue: N[] = [new N()];
           let head = 0;
           while (head < queue.length) {
             const cur = queue[head];
             head++;
             for (const nb of cur.next) { queue.push(nb); }
             console.log(cur.d);
           }
         }";
    let p = ok_src(bfs);
    let element_shares = calls(func(&p, "main"))
        .into_iter()
        .filter(|(c, a)| {
            matches!(c, Callee::Intrinsic(velt_sema::hir::Intrinsic::Share))
                && matches!(&a[0].kind, E::Index { .. })
        })
        .count();
    assert_eq!(element_shares, 0, "`queue[head]` is shared");
    // An array element is stored inline: a push may move it, so the `const` takes a share.
    let p = ok_src(
        "function main() { const xs: i64[][] = [[1]]; const s = xs[0]; xs.push([2]); console.log(s); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    // A `pop` may release the element: shared.
    let p = ok_src(
        "class N { d: i64 = 0; }
         function main() { const xs: N[] = [new N()]; const s = xs[0]; xs.pop(); console.log(s.d); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
}

#[test]
fn class_fields_are_shared() {
    let p = ok_src(
        "class U { items: i64[] = []; }
         function main() { const u = new U(); const out: i64[][] = []; out.push(u.items); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    ok_src(
        "class U { items: i64[] = []; }
         function main() { const u = new U(); const n = u.items; console.log(n); }",
    );
    // Replacing the field while `n` refers to it: `n` keeps the old array (a share).
    let p = ok_src(
        "class U { items: i64[] = []; }
         function main() { const u = new U(); const n = u.items; u.items = [2]; console.log(n); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    ok_src(
        "class U { name: string = \"n\"; getName(): string { return this.name; } }
         function main() { const u = new U(); const n = u.name; console.log(n, u.getName(), u.name); }",
    );
}

#[test]
fn struct_fields_move_separately() {
    ok_src(
        "struct P { a: i64[]; b: i64[]; }
         function main() { const p = ({ a: [1], b: [2] } as P); const a = p.a; const b = p.b; console.log(a, b); }",
    );
    for src in [
        "struct P { a: i64[]; b: i64[]; }
         function main() { const p = ({ a: [1], b: [2] } as P); const a = p.a; console.log(p.a, a); }",
        "struct P { a: i64[]; b: i64[]; }
         function main() { const p = ({ a: [1], b: [2] } as P); const a = p.a; console.log(p, a); }",
    ] {
        assert_eq!(shares(func(&ok_src(src), "main")), 1);
    }
    ok_src(
        "struct P { a: string; b: string; }
         function main() { const p = ({ a: \"x\", b: \"y\" } as P); const a = p.a; console.log(p, p.a, a); }",
    );
}

#[test]
fn copy_structs_copy_and_classes_move() {
    ok_src("struct P { x: f64; } function main() { const p = ({ x: 1.0 } as P); const q = p; console.log(p.x, q.x); }");
    let p = ok_src("class C { x: f64 = 1.0; } function main() { const p = new C(); const q = p; console.log(p.x, q.x); }");
    assert_eq!(shares(func(&p, "main")), 1);
}

#[test]
fn receivers_that_are_moved_from_are_owned() {
    let p = ok_src(
        "extend<T> Array<T> { take(): T[] { return this; } }
         function main() { const xs = [1, 2]; const ys = xs.take(); console.log(ys.length); }",
    );
    let take = p
        .defs
        .iter()
        .find_map(|d| match d {
            // The program's own `take`: std has others (`StringBuilder.take`).
            velt_sema::hir::Def::Fn(f) if f.name == "T[].take" => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!(take.params[0].mode, PassMode::Owned);
    assert_eq!(uses_of(func(&p, "main"), "xs"), vec![UseMode::Move]);
    let p = ok_src(
        "extend<T> Array<T> { take(): T[] { return this; } }
         function main() { const xs = [1, 2]; const ys = xs.take(); console.log(xs.length, ys.length); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
}

#[test]
fn prelude_unwrap_or_consumes_non_copy_receivers() {
    let p = ok_src(
        "function f(): string | null { return \"v\"; }
         function main() { const r = f(); const v = r.unwrapOr(\"d\"); console.log(v); }",
    );
    assert_eq!(uses_of(func(&p, "main"), "r"), vec![UseMode::Move]);
    ok_src(
        "function main() { const x: i64 | null = 5; console.log(x.unwrapOr(1), x.unwrapOr(2)); }",
    );
}

#[test]
fn narrowed_members_move_from_places_when_moved() {
    let p = ok_src(
        "type T = { kind: \"w\"; s: i64[] } | { kind: \"n\" };
         function take(t: T): i64[] { switch (t.kind) { case \"w\": return t.s; default: return []; } }
         function peek(t: T): number { switch (t.kind) { case \"w\": return t.s.length; default: return 0; } }
         function main() { console.log(take({ kind: \"w\", s: [1] }), peek({ kind: \"n\" })); }",
    );
    assert_eq!(func(&p, "take").params[0].mode, PassMode::Owned);
    assert_eq!(func(&p, "peek").params[0].mode, PassMode::Borrow);
    // A string taken out of a member is a copy: the param stays borrowed.
    let p = ok_src(
        "type T = { kind: \"w\"; s: string } | { kind: \"n\" };
         function take(t: T): string { switch (t.kind) { case \"w\": return t.s; default: return \"\"; } }
         function main() { console.log(take({ kind: \"w\", s: \"a\" })); }",
    );
    assert_eq!(func(&p, "take").params[0].mode, PassMode::Borrow);
}

#[test]
fn escaping_closures_move_or_share_captures() {
    let p = ok_src(
        "function main() { const s = [1]; const fs = [() => s]; console.log(s); console.log(fs[0]()); }",
    );
    let shared = p
        .defs
        .iter()
        .any(|d| matches!(d, velt_sema::hir::Def::Fn(f) if f.captures.iter().any(|c| c.share)));
    assert!(shared, "the closure shares `s`");
    // A string variable used after the closure is created is copied into it.
    ok_src(
        "function main() { const s = `a${1}`; const f = () => s; console.log(s); console.log(f()); }",
    );
    ok_src("function main() { const s = `a${1}`; const f = () => `${s}`; console.log(f()); }");
    // Non-escaping closures borrow.
    ok_src(
        "function main() { const s = `a${1}`; const xs = [1]; xs.forEach((x) => console.log(s, x)); console.log(s); }",
    );
}

#[test]
fn owned_params_can_be_function_values() {
    // The value's thunk takes another reference to the arguments the function keeps (#224).
    ok_src(
        "function keep(s: string): string { return s; }
         function main() { const f: (s: string) => string = keep; console.log(f(\"x\")); }",
    );
    ok_src(
        "class S { n: i64 = 0; }
         async function f(s: S): Promise<void> { s.n += 1; }
         async function main() { const g: (s: S) => Promise<void> = f; const s = new S(); await g(s); console.log(s.n); }",
    );
    // A promise too: the thunk passes another holder of it (#212).
    ok_src(
        "async function wait(p: Promise<i64>): Promise<i64> { return await p; }
         async function one(): Promise<i64> { return 1; }
         async function main() { const w: (p: Promise<i64>) => Promise<i64> = wait; console.log(await w(one())); }",
    );
}

#[test]
fn closures_share_their_params_and_captures() {
    ok_src(
        "function main() { const out: i64[][] = []; const xs: i64[][] = [[1]]; xs.forEach((x) => { out.push(x); }); }",
    );
    ok_src("function main() { const s = [1]; const f = () => { const t = s; return t; }; console.log(f()); }");
    // Strings are copied instead.
    ok_src("function main() { const out: string[] = []; const xs = [\"a\"]; xs.forEach((x) => { out.push(x); }); }");
    ok_src("function main() { const s = `a${1}`; const f = () => { const t = s; return t; }; console.log(f()); }");
}

#[test]
fn virtual_method_params_are_borrowed() {
    let p = ok_src(
        "class A { items: i64[][] = []; add(s: i64[]) { this.items.push(s); } }
         class B extends A { override add(s: i64[]) { this.items.push(s); } }
         function main() { let b = new B(); b.add([1]); }",
    );
    assert_eq!(func(&p, "A.add").params[1].mode, PassMode::Borrow);
    assert_eq!(shares(func(&p, "A.add")), 1);
}

#[test]
fn owned_arg_through_upcast_and_wrap() {
    let p = ok_src(
        "class A { n: i64 = 1; } class B extends A {}
         function keep(a: A): A { return a; }
         function opt(s: string | null): string | null { return s; }
         function main() { const b = new B(); keep(b); const s = `x${1}`; opt(s); }",
    );
    let main = func(&p, "main");
    let args: Vec<_> = calls(main)
        .into_iter()
        .filter(|(c, _)| matches!(c, Callee::Def(..)))
        .collect();
    assert!(
        matches!(&args[0].1[0].kind, E::Upcast(x) if matches!(x.kind, E::Local(_, UseMode::Move)))
    );
    assert!(
        matches!(&args[1].1[0].kind, E::WrapSome(x) if matches!(x.kind, E::Local(_, UseMode::Move)))
    );
}

#[test]
fn moves_in_loops_and_branches() {
    let p = ok_src(
        "function take(s: i64[]): i64[] { return s; }
         function main() { const s: i64[] = [1]; for (let i = 0; i < 2; i++) { take(s); } }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    ok_src(
        "function take(s: i64[]): i64[] { return s; }
         function main() { let s: i64[] = [1]; for (let i = 0; i < 2; i++) { take(s); s = [2]; } }",
    );
}

#[test]
fn try_catch_moves_are_joined() {
    let p = ok_src(
        "class E { m: string = \"e\"; }
         function take(s: i64[]): i64[] { return s; }
         function risky(): i64 { throw new E(); }
         function main() { const s: i64[] = [1]; try { take(s); risky(); } catch (e) { console.log(s); } }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
}

#[test]
fn global_constants_taken_over_are_module_state() {
    // Node evaluates a module constant once: one whose value is taken over is kept in the
    // module state (#1383), and the move shares it. Only reading it keeps it a constant.
    let slots = |src: &str| ok_src(src).module_state.map_or(0, |m| m.slots.len());
    let decl = "struct P { s: string; } const K: P = ({ s: \"k\" } as P);";
    assert_eq!(
        slots(&format!(
            "{decl} function main() {{ const p = K; console.log(p.s); }}"
        )),
        1
    );
    assert_eq!(
        slots(&format!("{decl} function main() {{ console.log(K.s); }}")),
        0
    );
    assert_eq!(
        slots("const S = \"k\"; function main() { const s = S; console.log(s, S); }"),
        0
    );
}

#[test]
fn destructuring_moves_or_borrows() {
    let p = ok_src(
        "function main() { const o = { a: `x${1}`, n: 1 }; const { a, n } = o; const k = a; console.log(k, n); }",
    );
    let main = func(&p, "main");
    assert!(uses_of(main, "o").contains(&UseMode::Move));
    let p2 = ok_src("function main() { const o = { a: `x${1}`, n: 1 }; const { a, n } = o; console.log(a, n, o.a); }");
    assert!(
        !uses_of(func(&p2, "main"), "o").contains(&UseMode::Move),
        "bindings borrow"
    );
    ok_src(
        "function main() { const o = { a: 1, n: 2 }; const { a, n } = o; console.log(a, n, o.a); }",
    );
    assert!(exprs(main)
        .iter()
        .any(|e| matches!(e.kind, E::AdtLit { .. })));
}

#[test]
fn fields_of_borrowed_values_are_shared() {
    ok_src("function main() { const xs = [{ a: [1] }]; const ys = xs.map((t) => t.a); }");
    ok_src("function main() { const xs = [{ a: [1] }]; const ys = xs.map((t) => t.a.clone()); }");
    ok_src("function main() { const xs = [{ a: `x${1}` }]; const ys = xs.map((t) => t.a); }");
}

#[test]
fn object_types_are_not_copy() {
    let p = ok_src(
        "type P = { x: i64 };
         function main() { const a: P = { x: 1 }; const b = a; console.log(a.x, b.x); }",
    );
    assert_eq!(shares(func(&p, "main")), 1);
    ok_src(
        "struct S { x: i64; }
         function main() { const a = ({ x: 1 } as S); const b = a; console.log(a.x, b.x); }",
    );
}

/// A union passed as `any` is matched, and the arm's binding becomes a move after `moved_roots`
/// ran (`Flip`, which also moves the matched param): only the next visit of the body sees the
/// param moved and makes it owned, so a visit that flipped a binding is followed by another
/// (#4182; std's `anyHasOwnProxy` has this shape).
#[test]
fn a_param_moved_through_a_flipped_binding_is_owned() {
    let p = ok_src(
        "function keepAny(s: any): any { return s; }
         function take(o: any, k: string | symbol): any {
           if (o instanceof Map) { return keepAny(k); }
           return keepAny(k);
         }
         function main() { console.log(take(1, `x${1}`)); }",
    );
    assert_eq!(func(&p, "take").params[1].mode, PassMode::Owned);
}

/// A body that calls itself reads its own modes: once a visit makes `s` owned, the next visit
/// patches the recursive call to move it too (#4182).
#[test]
fn a_recursive_call_moves_to_the_param_its_own_visit_made_owned() {
    let p = ok_src(
        "function keep(s: string): string { return s; }
         function r(s: string, n: i64): string { if (n == 0) { return keep(s); } return r(s, n - 1); }
         function main() { console.log(r(`x${1}`, 3)); }",
    );
    let r = func(&p, "r");
    assert_eq!(r.params[0].mode, PassMode::Owned);
    assert_eq!(uses_of(r, "s"), vec![UseMode::Move, UseMode::Move]);
}
