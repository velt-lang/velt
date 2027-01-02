//! Closure captures: stored closures keep their own copies unless the variable is assigned while
//! another party still sees it; then it lives in a shared cell (`LocalDef::boxed`, semantics
//! stage 2). Closures handed to storing intrinsics (`push`) escape.

mod common;

use common::hir_walk::func;
use common::programs::{err_src, ok_src};

/// Is local `name` of function `f` of program `p` a shared cell?
fn boxed(p: &velt_sema::hir::Program, f: &str, name: &str) -> bool {
    func(p, f)
        .body
        .locals
        .iter()
        .any(|l| l.name == name && l.boxed)
}

#[test]
fn assigning_after_an_escaping_capture_makes_a_cell() {
    let p = ok_src(
        "function main() { let k = 1; const fs = [(x: i64): i64 => x + k]; k = 5;
           console.log(fs[0](1), k); }",
    );
    assert!(boxed(&p, "main", "k"));
    let p = ok_src(
        "function main() { let n = 0; const hs = [() => n];
           [1, 2].forEach((x) => { n += x; }); console.log(hs[0]()); }",
    );
    assert!(boxed(&p, "main", "n"));
    let p = ok_src(
        "function keep(f: () => void): () => void { return f; }
         function main() { let c = 0; const inc = keep(() => { c += 1; }); inc(); console.log(c); }",
    );
    assert!(boxed(&p, "main", "c"));
    // A `const` closure that is only called borrows instead (`ownership::local_closures`): no
    // cell, and it sees the variable's current value.
    for src in [
        "function main() { let k = 1; const f = (x: i64): i64 => x + k; k = 5; console.log(f(1), k); }",
        "function main() { let c = 0; const inc = () => { c += 1; }; inc(); console.log(c); }",
    ] {
        let p = ok_src(src);
        assert!(!func(&p, "main").body.locals.iter().any(|l| l.boxed), "{src}");
    }
    // The closure is the only user afterwards: it keeps its own copy, no cell.
    let p = ok_src(
        "function make(): () => i64 { let n = 0; return () => { n += 1; return n; }; }
         function main() { console.log(make()()); }",
    );
    assert!(!boxed(&p, "make", "n"));
}

#[test]
fn a_field_written_after_a_capture_makes_no_cell() {
    // The closure and the function refer to one object, whose field every holder sees.
    let p = ok_src(
        "class Button { id = 1; on: (() => number) | null = null;
           wire() { this.on = () => this.id; this.id += 1; } }
         function main() {
           const b = new Button(); b.wire(); const c = new Button();
           c.on = () => c.id + b.id; c.id = 5; b.id++;
           const o = { n: 1, f: null as (() => number) | null }; o.f = () => o.n; o.n = 7;
           console.log(b.on?.(), c.on?.(), o.f?.()); }",
    );
    assert!(!func(&p, "Button.wire").body.locals.iter().any(|l| l.boxed));
    assert!(!func(&p, "main").body.locals.iter().any(|l| l.boxed));
    // Another object in the variable, or another element in its tuple, is a new value of it.
    let p = ok_src(
        "class B { id = 1; }
         function main() {
           let b = new B(); let t: [number, number] = [1, 2]; const fs = [() => b.id + t[0]];
           b.id = 2; b = new B(); t[0] = 5; console.log(fs[0](), b.id, t[0]); }",
    );
    assert!(boxed(&p, "main", "b") && boxed(&p, "main", "t"));
}

#[test]
fn async_closures_keep_their_own_copies() {
    // One that may run on another thread (spawned) keeps its own copy.
    let r = err_src(
        "async function main() { let k = 1; const f = async (): Promise<i64> => k; k = 5;
           console.log(await spawn(f()), k); }",
    );
    assert!(
        r.contains("cannot assign to `k` after a stored closure captured it"),
        "{r}"
    );
    // One that stays on its task shares the variable, in a cell (#208).
    let p = ok_src(
        "async function main() { let k = 1; const f = async (): Promise<i64> => k; k = 5;
           console.log(await f(), k); }",
    );
    assert!(boxed(&p, "main", "k"));
}

#[test]
fn for_loop_step_and_non_escaping_captures_are_fine() {
    let p = ok_src(
        "function main() { const gs: (() => i64)[] = [];
           for (let i = 0; i < 3; i++) { gs.push(() => i); }
           let m = 10; const ys = [1].map((x) => x + m); m = 20; console.log(ys, m, gs.length); }",
    );
    assert!(!boxed(&p, "main", "i"));
    assert!(!boxed(&p, "main", "m"));
}

#[test]
fn closure_pushed_into_an_array_escapes() {
    let p = ok_src(
        "function main() { let w = 0; const fs: (() => i64)[] = [];
           fs.push(() => w); w++; console.log(fs[0]()); }",
    );
    assert!(boxed(&p, "main", "w"));
}

#[test]
fn a_closure_that_went_out_of_scope_does_not_pin_its_captures() {
    let p = ok_src(
        "function main() { let w = 0; let t = 0;
           while (w < 3) { w++; const f = (x: i64): i64 => x + w; t += f(1); } console.log(t); }",
    );
    assert!(!boxed(&p, "main", "w"));
}

#[test]
fn a_for_head_variable_a_nested_closure_assigns_lives_in_a_cell() {
    // Each iteration has its own cell (velt_vir `loop_cells.rs`); the counter no closure sees has
    // none.
    let p = ok_src(
        "function main() { const fs: (() => number)[] = [];
           for (let a = 0, n = 0; n < 3; n++) {
             fs.push(() => { const g = () => { a += 10; }; g(); return a; }); }
           for (let [b, m] = [0, 0]; m < 3; m++) {
             fs.push(() => { const g = () => { b += 10; }; g(); return b; }); }
           console.log(fs.length); }",
    );
    assert!(boxed(&p, "main", "a") && boxed(&p, "main", "b"));
    assert!(!boxed(&p, "main", "n") && !boxed(&p, "main", "m"));
}

#[test]
fn errors_of_unshareable_captures_come_in_declaration_order() {
    // Each variable that a spawned closure copies and a closure created inside a stored closure
    // assigns is an error; they are reported in the order the variables are declared, not in the
    // order of a hash set.
    let one = |v: &str| {
        format!(
            "let {v}: i64 = 0;
             fs.push(() => {{ const g = () => {{ {v} = 2; }}; g(); }});
             const f_{v} = async (): Promise<i64> => {v};
             console.log(await spawn(f_{v}()));"
        )
    };
    let src = format!(
        "async function main() {{ const fs: (() => void)[] = []; {} {} {} {}
           console.log(fs.length); }}",
        one("a"),
        one("b"),
        one("c"),
        one("d")
    );
    let r = err_src(&src);
    let at = |v: &str| {
        r.find(&format!(
            "`{v}` is assigned by a closure created inside another closure"
        ))
        .unwrap_or_else(|| panic!("no error for `{v}`:\n{r}"))
    };
    assert!(
        at("a") < at("b") && at("b") < at("c") && at("c") < at("d"),
        "{r}"
    );
}

/// A `const` used by the function in its own initializer, typed by a cast, has the cast's type:
/// an error inside a type the cast names is reported where it is, not again as "type annotation
/// needed" for the constant (sigx's `patchProp.ts`, #379).
#[test]
fn a_late_const_typed_by_a_cast_reports_no_annotation_error() {
    let r = err_src(
        "interface AppCtx { name: string; extra: Missing }
         interface Invoker { (e: string): void; value: (x: string) => void; ctx?: AppCtx | null }
         function make(fn: (x: string) => void): Invoker {
           const invoker = function (e: string) { invoker.value(e); } as Invoker;
           invoker.value = fn;
           return invoker;
         }
         function main() { make((x) => console.log(x))(\"a\"); }",
    );
    assert!(r.contains("cannot find type `Missing`"), "{r}");
    assert!(!r.contains("type annotation needed"), "{r}");
}

/// What a function captures that reads itself as a value has a cell where the function may put itself there, so
/// that the ring is collected (`ownership::own_rings`), and none where it can't, which would cost at each call.
#[test]
fn a_function_that_keeps_itself_has_its_lists_in_cells() {
    let cell = |body: &str| {
        let src = format!(
            "type Op = (x: number) => number;
             const given = (g: Op): void => {{}};
             function declared(g: Op, n: number): number {{ return n; }}
             let last: Op | null = null;
             const keeps: Op[] = [];
             function main() {{
               const ops: Op[] = [(x) => x + 1];
               const me: Op = (x) => {{ {body} return x; }};
               console.log(me(1));
             }}
             main();"
        );
        boxed(&ok_src(&src), "main", "ops")
    };
    for body in [
        "ops.push(me);",
        "ops[0] = me;",
        "const other = ops; other.push(me);",
        "[1].forEach(() => { ops.push(me); });",
        "ops[0](1); const o = { ops, me }; x += o.ops.length;",
        "[1].forEach(() => { const o = { me }; x += o.me(1); ops.push(o.me); });",
        "keeps.push(me); ops.push(keeps[0]);",
        "ops.push((y) => me(y));",
        "const other: Op = (y) => me(y); ops[0] = other;",
        "const other = me; ops[0] = other;",
    ] {
        assert!(cell(body), "{body}");
    }
    for body in [
        "if (x < 0) { given(me); } return ops[0](x);",
        "for (const op of ops) { x += op(x); } if (last === me) { return 0; }",
        "const op = ops[ops.length - 1]; x += op(x) + declared(me, 2);",
        "ops.push((y) => y); me(x - 1);",
        "x += [1, 2].map((y) => me(y - 2)).length + ops[0](x);",
        "const other = me; x += other(x) + ops[0](x);",
        "const f = () => ops[0](x); declared(me, 10); x += f();",
    ] {
        assert!(!cell(body), "{body}");
    }
    // What they are given is no number, but holds no function either.
    let walk = |node: &str| {
        let src = format!(
            "class Tree {{ {node} kids: Tree[] = []; n = 1; }}
             function main() {{
               let sum = 0;
               const seers: ((t: Tree) => void)[] = [(t) => {{ sum += t.n; }}];
               const walk = (t: Tree): void => {{
                 for (const see of seers) {{ see(t); }}
                 t.kids.forEach(walk);
               }};
               walk(new Tree());
               console.log(sum);
             }}
             main();"
        );
        boxed(&ok_src(&src), "main", "seers")
    };
    assert!(!walk(""));
    // Nor is one that they hold in the way: `forEach` is only lent the function.
    assert!(!walk("then: ((t: Tree) => void) | null = null;"));
}
