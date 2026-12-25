//! What the names of a pattern hold (lower/pattern.rs): a text taken out of a copy of the value,
//! which nothing else reaches, is the copy's; anything else that may be replaced takes a share.

use super::*;
use crate::vir::{Callee, Terminator};

/// How often `f`, whose body is `body`, takes a share of a string or of what holds one.
fn shares(body: &str) -> usize {
    let v = lower_src(&format!(
        "const pairs: [number, string][] = [[1, \"a\" + Date.now()]];\n\
         type Row = {{ name: string; at: {{ place: string }} }};\n\
         function f(xs: [number, string][], rows: Row[]): number {{\n{body}\n}}\n\
         console.log(f([[1, \"a\" + Date.now()]], [{{ name: \"n\", at: {{ place: \"p\" }} }}]));\n"
    ));
    (user_fn(&v, "f").blocks.iter())
        .filter(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Func(f),
                ..
            } => {
                let name = &v.funcs[f.0 as usize].symbol;
                name.ends_with("strClone") || name.starts_with("_Gshare_")
            }
            _ => false,
        })
        .count()
}

#[test]
fn a_text_of_the_copy_a_pattern_takes_apart_is_shared_once() {
    let body = "let s = 0;\n\
        for (let i = 0; i < pairs.length; i++) {\n\
          const [k, v] = pairs[i];\n  s += k + v.length;\n  pairs[i][0] = k + 1;\n}\n\
        return s + xs.length;";
    assert_eq!(shares(body), 1, "{body}");
}

#[test]
fn a_text_further_in_has_a_share_of_its_own() {
    // `at` names the object `place` is in, and is written through.
    let one = shares("const { at } = rows[0]; at.place = \"q\"; return 1;");
    let both =
        shares("const { at, at: { place } } = rows[0]; at.place = \"q\"; return place.length;");
    assert!(both > one, "{both} shares, {one} without `place`");
}
