//! A function deep inside an object held as `any` is found (`fn_hiding::boxed`) though the walk of
//! another type that holds the object too ends before it gets there: what one walk left out, a
//! later one looks for.

mod common;

use common::programs::{err_src, ok_src};
use velt_sema::hir::{Def, DefId, FnWrapped};

/// The types `R0` to `R399` in a ring, each with the next one in a field. Values of `R0` and
/// `R200` are held as `any`, and a walk from either ends past the other one: it finds the function
/// in the 190th type from its start and not the one the other starts before. So whichever walk is
/// first, the second has to look into types the first has seen. Each function, read out of its
/// `any` as one that takes nothing, is widened to a type that takes `to` (`x: ` or `x?: `).
fn ring(to: &str) -> String {
    let mut out = String::new();
    for i in 0..400 {
        let f = match i {
            190 => "; f: (x?: number) => number",
            390 => "; f: (x?: string) => string",
            _ => "",
        };
        let next = (i + 1) % 400;
        out += &format!("interface R{i} {{ r{i}: R{next} | null{f} }}\n");
    }
    out += "function main() {\n";
    for (end, f) in [
        (190, "(x?: number) => x ?? 1"),
        (390, "(x?: string) => x ?? \"\""),
    ] {
        out += &format!("  const v{end}: R{end} = {{ r{end}: null, f: {f} }};\n");
        for i in (end - 190..end).rev() {
            out += &format!("  const v{i}: R{i} = {{ r{i}: v{} }};\n", i + 1);
        }
    }
    for (start, ty, arg) in [(0, "number", "5"), (200, "string", "\"five\"")] {
        let end = start + 190;
        out += &format!("  let c{start}: any = v{start};\n");
        out += &format!(
            "  for (let i = {start}; i < {end}; i++) {{ c{start} = c{start}[`r${{i}}`]; }}\n"
        );
        out += &format!("  const f{start} = c{start}.f as () => {ty};\n");
        out += &format!("  const g{start}: ({to}{ty}) => {ty} = f{start};\n");
        out += &format!("  console.log(g{start}({arg}));\n");
    }
    out + "}\n"
}

/// An argument that may be left out can't be passed on, so each widening is refused.
#[test]
fn a_function_past_the_end_of_another_walk_is_found() {
    let diags = err_src(&ring("x?: "));
    let refused = diags.matches("by passing it only the first arguments");
    assert_eq!(refused.count(), 2, "{diags}");
}

/// Any other argument is passed on (the program prints `5` and `five`), by the entry each cast's
/// closure has where its function is found.
#[test]
fn a_function_past_the_end_of_another_walk_gets_its_argument() {
    let p = ok_src(&ring("x: "));
    // A cast's closure takes only what it captured, the wrapper each widening makes an argument too.
    let cast = |d: &DefId| match &p.defs[d.0 as usize] {
        Def::Fn(f) => f.name.starts_with("main::") && f.params.len() == 1,
        _ => false,
    };
    let passes_on =
        |(d, w): &(&DefId, &FnWrapped)| matches!(w, FnWrapped::HiddenLocal(..)) && cast(d);
    assert_eq!(p.fn_wrappers.iter().filter(passes_on).count(), 2);
}
