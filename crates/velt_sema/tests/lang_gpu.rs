//! `@gpu` (docs/internals/design/gpu.md): that a mistake
//! is told once and with the way from the marked function. The refusals are in the goldens
//! `tests/golden/std/gpu_refused*`.

mod common;

use common::programs::{err_src, ok_src};

const HEAD: &str = "import * as g from \"velt/gpu\";\nimport { gpu } from \"velt/gpu\";\n";

fn err(rest: &str) -> String {
    err_src(&format!("{HEAD}{rest}\nfunction main() {{}}\n"))
}

/// The errors of a marked function with the body `body`, after the declarations `before`.
fn err_in(before: &str, body: &str) -> String {
    err(&format!(
        "{before}\n@gpu\nfunction f(x: f32[], n: u32[], k: f32, i: u32): void {{ {body} }}"
    ))
}

#[test]
fn one_mistake_is_one_error() {
    // What follows from a variable that is an error is none of its own.
    let got = err_in(
        "",
        "const s = `a${i}`; n[i] = s.length as u32; const t = s + s;",
    );
    assert_eq!(got.matches("error:").count(), 1, "{got}");
    // Two marked functions reach one helper: told once.
    let got = err("function bad(a: f32): f32 { throw new Error(\"no\"); }\n\
         @gpu\nfunction p(x: f32[]): void { x[0] = bad(1.0); }\n\
         @gpu\nfunction q(x: f32[]): void { x[0] = bad(2.0); }");
    assert_eq!(got.matches("error:").count(), 1, "{got}");
}

#[test]
fn an_error_in_a_helper_names_the_way() {
    let got = err(
        "function deepest(a: f32): f32 { const xs: f32[] = [a]; return xs[0]; }\n\
         function deeper(a: f32): f32 { return deepest(a); }\n\
         @g.gpu\nfunction top(x: f32[]): void { x[0] = deeper(1.0); }",
    );
    assert!(got.contains("error: `deepest` makes an array"), "{got}");
    let way = "= note: called from `deeper`, called from `top`, marked `@gpu`";
    assert!(got.contains(way), "{got}");
}

#[test]
fn recursion_is_told_where_the_round_begins() {
    let got = err(
        "function even(n: u32): bool {\n  return n === 0 ? true : odd(n - 1);\n}\n\
         function odd(n: u32): bool {\n  return n === 0 ? false : even(n - 1);\n}\n\
         @gpu\nfunction top(n: u32[]): void { n[0] = even(3) ? 1 : 0; }",
    );
    let want = "4:27: error: `even` calls itself through others (even → odd → even)";
    assert!(got.contains(want), "{got}");
    let got = err("@gpu\nfunction down(n: u32): u32 { return n < 1 ? 0 : down(n - 1); }");
    assert!(got.contains("`down` calls itself (down → down)"), "{got}");
}

#[test]
fn a_constant_without_a_type_has_a_fix() {
    let got = err_in("", "const half = 0.5; x[i] = half as f32;");
    assert!(got.contains("write `const half: f32 = …`"), "{got}");
    let got = err_in("", "const two = 2; n[two] = 1;");
    assert!(
        got.contains("write `const two: u32 = …`, or `i32` or `f32`"),
        "{got}"
    );
}

#[test]
fn a_constant_that_makes_an_f64_is_named_where_it_mixes() {
    let src = "const DRAG = 0.5;\n@gpu\nfunction f(s: f32[], i: u32): void {\n  const k = 0.5;\n\
        \x20 s[i] = s[i] * k * DRAG;\n}";
    let got = err(src);
    assert!(got.contains("7:10: error: mismatched types"), "{got}");
    for (at, name) in [("3:7", "DRAG"), ("6:9", "k")] {
        let want =
            format!("{at}: `{name}` is a `number`, an `f64`: for an `f32` write `{name}: f32 = …`");
        assert!(got.contains(&want), "{want}: {got}");
    }
    // The expression is told once.
    assert_eq!(got.matches("7:10: error").count(), 1, "{got}");
    // A program without a mark reads as before.
    let plain = err(&src.replace("@gpu\n", ""));
    assert!(
        plain.contains("mismatched types") && !plain.contains("`DRAG`"),
        "{plain}"
    );
}

#[test]
fn a_parameter_must_have_a_place_there() {
    let got = err("@gpu\nfunction f(on: bool[], i: u32): void { on[i] = true; }");
    assert!(got.contains("`on` is a `bool[]`"), "{got}");
    assert!(got.contains("write `u32[]`, with 0 and 1"), "{got}");
    for (ty, want) in [
        ("string", "is a string"),
        ("f64", "is an `f64`"),
        ("number[]", "takes an array whose element is an `f64`"),
        ("u8[]", "is of type `u8`"),
        ("[f32, f32]", "is a tuple"),
    ] {
        let got = err(&format!("@gpu\nfunction f(a: {ty}): void {{}}"));
        assert!(got.contains(want), "{ty}: {got}");
    }
    let got = err("@gpu\nfunction f(a: f32): string { return \"\"; }");
    assert!(
        got.contains("`f` returns something that is a string"),
        "{got}"
    );
}

#[test]
fn the_mark_goes_on_a_plain_top_level_function() {
    for (src, want) in [
        (
            "@gpu\nfunction f<T>(a: T): void {}",
            "a function without type parameters",
        ),
        (
            "@gpu\nasync function f(): Promise<void> {}",
            "a function that isn't `async`",
        ),
        (
            "@gpu\nfunction* f(): Generator<f32> {}",
            "a function, not a generator",
        ),
        (
            "function o(): void { @gpu\nfunction f(): void {} }",
            "a top-level function, not to one declared in a body",
        ),
    ] {
        let got = err(src);
        assert!(
            got.contains(&format!("`@gpu` applies to {want}")),
            "{src}: {got}"
        );
    }
}

/// What the goldens of the printed text will show: these programs have no errors.
#[test]
fn what_a_graphics_card_has_is_accepted() {
    let body = include_str!("gpu/accepted.velt");
    ok_src(body);
}
