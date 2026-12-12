//! An argument held by another argument of the same call (`g(b.o, b)`) is a share where code the
//! call runs without naming it may replace a part on the way to it (#4579,
//! `ownership/exclusive/overlap.rs`), and stays a borrow everywhere else.

mod common;

use common::hir_walk::{exprs, func};
use common::programs::ok_src;
use velt_sema::hir::{Callee, Expr, ExprKind as E, Intrinsic, StmtKind as S};

const PRE: &str = "
class I2 { s: string = \"a\"; }
class C2 { c: I2 = new I2(); xs: I2[] = [new I2()]; }
function S<T>(q: T): number { return `${q}`.length; }
function g(w: C2, q: A2): number { const x = w.c; S(q); return x.s.length; }
function plain(w: C2, q: A2): number { return w.c.s.length + q.k; }
";

/// The shares in `main`'s body.
fn shares(src: &str) -> usize {
    let p = ok_src(&format!("{PRE}{src}"));
    exprs(func(&p, "main"))
        .into_iter()
        .filter(|e| is_share(e))
        .count()
}

fn is_share(e: &Expr) -> bool {
    matches!(
        &e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            ..
        }
    )
}

#[test]
fn a_part_beside_its_holder_is_shared_where_a_hook_replaces_it() {
    let hook = "class A2 { o: C2 = new C2(); k: number = 1;
                  toString(): string { this.o.c = new I2(); return \"a\"; } }";
    assert_eq!(
        shares(&format!(
            "{hook} function main() {{ const b = new A2(); console.log(g(b.o, b)); }}"
        )),
        1
    );
    // A callee that runs no code it does not name keeps the borrow.
    assert_eq!(
        shares(&format!(
            "{hook} function main() {{ const b = new A2(); console.log(plain(b.o, b)); }}"
        )),
        0
    );
}

#[test]
fn a_hook_that_replaces_nothing_keeps_the_borrow() {
    // It writes a number only, or there is no hook.
    for class in [
        "class A2 { o: C2 = new C2(); k: number = 1; toString(): string { this.k++; return \"a\"; } }",
        "class A2 { o: C2 = new C2(); k: number = 1; }",
    ] {
        assert_eq!(
            shares(&format!(
                "{class} function main() {{ const b = new A2(); console.log(g(b.o, b)); }}"
            )),
            0,
            "{class}"
        );
    }
}

#[test]
fn only_the_fields_hidden_code_replaces_count() {
    // A function value empties an array of another class only: nothing on the way from `b` to
    // `b.o`, nor below it, is replaced. One that empties `b.o.xs` makes the share.
    let src = |field: &str| {
        format!(
            "class D {{ zs: I2[] = []; }}
             class A2 {{ o: C2 = new C2(); k: number = 1; toString(): string {{ this.k++; return \"a\"; }} }}
             const f = (d: D, a: A2) => {{ {field} }};
             function main() {{
               const b = new A2(); const d = new D();
               f(d, new A2());
               console.log(g(b.o, b));
             }}"
        )
    };
    assert_eq!(shares(&src("d.zs.pop();")), 0);
    assert_eq!(shares(&src("a.o.xs.pop();")), 1);
}

#[test]
fn a_closure_converting_the_holder_shares_the_receiver() {
    let src = "class A2 { o: C2 = new C2(); k: number = 1;
                 toString(): string { this.o.xs = []; return \"a\"; } }
        function main() {
          const b = new A2();
          let n = 0;
          b.o.xs.forEach((x) => { S(b); n += x.s.length; });
          console.log(n);
        }";
    assert_eq!(shares(src), 1);
}

#[test]
fn a_loop_over_a_part_given_with_its_holder_holds_the_array() {
    let src = "class A2 { o: C2 = new C2(); k: number = 1;
                 toString(): string { this.o.xs = []; return \"a\"; } }
        function take(x: I2, q: A2): number { S(q); return x.s.length; }
        function main() {
          const b = new A2();
          let n = 0;
          for (const x of b.o.xs) { n += take(x, b); }
          console.log(n);
        }";
    let p = ok_src(&format!("{PRE}{src}"));
    let main = func(&p, "main");
    let iterated_share = main.body.block.stmts.iter().any(|s| match &s.kind {
        S::ForOf { iter, .. } => is_share(iter),
        _ => false,
    });
    assert!(iterated_share, "the loop does not hold `b.o.xs`");
}
