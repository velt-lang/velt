//! Members of an `any` value (body/expr/dynamic_member.rs): the source text a failed call names,
//! and the member slots std's `concat` of a held class instance needs.

mod common;

use common::hir_walk::{exprs, func};
use common::programs::ok_src;
use velt_sema::hir::{ExprKind as E, Lit};

/// The string literals of `main`.
fn texts(src: &str) -> Vec<String> {
    let p = ok_src(src);
    exprs(func(&p, "main"))
        .into_iter()
        .filter_map(|e| match &e.kind {
            E::Lit(Lit::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_failed_call_names_a_number_key_as_js_prints_it() {
    // Node's `TypeError: o[…] is not a function` spells the key as `String(n)` (#3769): the
    // shortest digits that round-trip, the exponent form from 1e21 and below 1e-6.
    for (key, text) in [
        ("1658206780088562.25", "o[1658206780088562.2]"),
        ("1e21", "o[1e+21]"),
        ("1e-7", "o[1e-7]"),
        ("-0", "o[0]"),
        ("1.5", "o[1.5]"),
        ("123456789012345680000", "o[123456789012345680000]"),
        ("-2.5", "o[-2.5]"),
    ] {
        let lits = texts(&format!(
            "function main(): void {{ const o: any = {{}}; o[{key}](); }}"
        ));
        assert!(lits.iter().any(|s| s.contains(text)), "{key}: {lits:?}");
    }
}

/// A class with a `toString()` whose instance user code holds in an `any`, then `tail`.
fn held_text(tail: &str) -> String {
    format!(
        "class Named {{\n  toString(): string {{\n    return \"named\";\n  }}\n}}\n\
         function main() {{\n  const held: any = new Named();\n  console.log(typeof held);\n{tail}}}\n"
    )
}

#[test]
fn a_held_text_class_makes_the_member_slots_only_where_concat_is_called() {
    // std's `concat` writes its values as `String(x)` does, calling a held instance's
    // `toString()` through `any`: that needs the member slots, which cost every build that has
    // them (#4312). Without a `concat` call nothing calls it.
    let p = ok_src(&held_text(""));
    assert!(p.dyn_members.is_none());
    let p = ok_src(&held_text("  console.log(\"a\".concat(held));\n"));
    assert!(p.dyn_members.is_some());
    // Strings, numbers and booleans alone are checked as `s + a + b`: no `any` there.
    let s = "  const s: string = \"a\";\n  console.log(s.concat(\"b\", 1, true));\n";
    let p = ok_src(&held_text(s));
    assert!(p.dyn_members.is_none());
    let s = "  const o: any = 2;\n  console.log(\"a\".concat(\"b\", o));\n";
    let p = ok_src(&held_text(s));
    assert!(p.dyn_members.is_some());
    let p = ok_src(&held_text("  console.log([1].concat([2]));\n"));
    assert!(p.dyn_members.is_none());
}
