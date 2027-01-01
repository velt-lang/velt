//! A function deep inside an object held as `any` is found (`fn_hiding::boxed`) though the walk of
//! a larger type that holds the object too ends before it gets there: what one walk left out, a
//! later one looks for.

mod common;

use common::programs::{err_src, ok_src};
use velt_sema::hir::FnWrapped;

/// `A` holds `Q0`, whose function is 240 types down, and `P0`, 150 types deep, which its walk
/// looks into first; an `A` and a `Q0` are both held as `any`. The function, read out of it as one that
/// takes nothing, is widened to the type `to`.
fn deep_and_wide(to: &str) -> String {
    let (p, q) = (150, 240);
    let mut out = String::new();
    for (name, n, end) in [
        ("P", p, "end: number"),
        ("Q", q, "cb: (x?: number) => number"),
    ] {
        for i in 0..n {
            let field = name.to_lowercase();
            out += &format!(
                "interface {name}{i} {{ {field}{i}: {name}{} | null }}\n",
                i + 1
            );
        }
        out += &format!("interface {name}{n} {{ {end} }}\n");
    }
    out += "interface A { b: Q0; z: P0 }\nfunction deep(): Q0 {\n";
    out += &format!("  const v{q}: Q{q} = {{ cb: (x?: number) => x ?? 1 }};\n");
    for i in (0..q).rev() {
        out += &format!("  const v{i}: Q{i} = {{ q{i}: v{} }};\n", i + 1);
    }
    out += "  return v0;\n}\nfunction main() {\n  const b = deep();\n  \
            const a: A = { b, z: { p0: null } };\n  const whole: any = a;\n  \
            const held: any = b;\n  let cur: any = held;\n";
    out += &format!("  for (let i = 0; i < {q}; i++) {{ cur = cur[`q${{i}}`]; }}\n");
    out + &format!(
        "  const f = cur.cb as () => number;\n  const g: {to} = f;\n  \
         console.log(g(5), typeof whole);\n}}\n"
    )
}

/// An argument that may be left out can't be passed on, so the widening is refused where the function is found.
#[test]
fn a_function_past_the_end_of_another_walk_is_found() {
    let diags = err_src(&deep_and_wide("(x?: number) => number"));
    assert!(
        diags.contains("by passing it only the first arguments"),
        "{diags}"
    );
}

/// Any other argument is passed on (the program prints 5), by the entry that the cast's closure has where the
/// function is found.
#[test]
fn a_function_past_the_end_of_another_walk_gets_its_argument() {
    let p = ok_src(&deep_and_wide("(x: number) => number"));
    let passes_on = |w: &FnWrapped| matches!(w, FnWrapped::HiddenLocal(..));
    assert!(p.fn_wrappers.values().any(passes_on));
}
