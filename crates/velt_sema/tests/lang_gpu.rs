//! `@gpu` and `gpuCode` (docs/internals/design/gpu.md): what a marked function may not do, with the
//! message and the way from the marked function; and the names in the printed text, which nothing
//! else in a program changes. The printed text itself is in the goldens `tests/golden/std/gpu_*`.

mod common;

use common::programs::{err_src, ok_src};
use velt_sema::hir::{Callee, Def, Expr, ExprKind, Lit, Program, StmtKind};

const HEAD: &str = "import * as g from \"velt/gpu\";\nimport { gpu, gpuCode } from \"velt/gpu\";\n";

fn err(rest: &str) -> String {
    err_src(&format!("{HEAD}{rest}\nfunction main() {{}}\n"))
}

/// The errors of a marked function with the body `body`, after the declarations `before`.
fn err_in(before: &str, body: &str) -> String {
    err(&format!(
        "{before}\n@gpu\nfunction f(x: f32[], n: u32[], k: f32, i: u32): void {{ {body} }}"
    ))
}

/// What a body does that no graphics card can, and a part of the message.
const REFUSED: &[(&str, &str, &str)] = &[
    ("", "const s = `a${i}`;", "`f` makes a string"),
    ("", "const s = \"a\";", "a string"),
    ("", "console.log(i);", "`f` prints"),
    ("", "throw new Error(\"no\");", "`f` throws"),
    ("", "try { x[i] = 1.0; } finally { n[i] = 1; }", "`f` uses `try`"),
    ("", "const g = (a: f32): f32 => a * k; x[i] = g(1.0);", "`f` makes a function value"),
    ("", "function inner(): f32 { return k; } x[i] = inner();", "function value"),
    ("", "const xs: f32[] = [k, k]; x[i] = xs[0];", "`f` makes an array"),
    ("", "x.push(1.0);", "`f` changes an array's length"),
    ("", "const y = x; y[0] = 1.0;", "`f` keeps an array in a variable"),
    ("", "const v = i > 0 ? x : x; v[0] = 1.0;", "chooses between arrays"),
    ("", "const p = { a: k }; x[i] = p.a;", "`f` makes an object"),
    ("class C { v: f32 = 1.0; }", "const c = new C(); x[i] = c.v;", "`f` makes an object"),
    ("", "const t: [f32, u32] = [k, i]; x[i] = t[0];", "`f` makes a tuple"),
    ("", "const half = 0.5; x[i] = half as f32;", "a `number` in `half`, which is an `f64`"),
    ("", "x[i] = (k as f64) as f32;", "`f` uses an `f64`"),
    ("", "const w: u64 = i as u64; n[i] = w as u32;", "a value of type `u64`"),
    ("", "const w: u8 = i as u8; n[i] = w as u32;", "a value of type `u8`"),
    ("", "n[i] = (x.length - 1) as u32;", "an array's `length`, a `number`"),
    ("let count: u32 = 0;", "n[i] = count;", "reads `count`, a `let` of its module"),
    ("const K = 0.5;", "x[i] = 1.0; const y = K; n[0] = 1;", "a `number` in `y`"),
    ("function late(): f32 { return 1.0; } const L: f32 = late();", "x[i] = L;", "whose value isn't written out"),
    ("", "while (true) { x[i] = 1.0; }", "a loop without an end"),
    ("", "switch (i) { case 0: x[i] = 1.0; case 1: x[i] = 2.0; }", "a `case` that runs on into the next"),
    ("", "switch (k) { case 1.0: x[i] = 1.0; break; }", "something other than an `i32` or `u32`"),
    ("", "a: for (let p: u32 = 0; p < 3; p++) { for (let q: u32 = 0; q < 3; q++) { if (q > p) { break a; } x[q] = 1.0; } }", "leaves an outer loop"),
    ("", "a: for (let p: u32 = 0; p < 3; p++) { for (let q: u32 = 0; q < 3; q++) { if (q > p) { continue a; } x[q] = 1.0; } }", "goes on with an outer loop"),
    ("", "n[i] = i / 0;", "divides a whole number by zero"),
    ("const Z: u32 = 0;", "n[i] %= Z;", "divides a whole number by zero"),
    ("", "x[i] = 1.0 / 0.0;", "this is infinite"),
    ("const T: readonly u32[] = [1, 2];", "n[i] = T[2];", "index 2 is outside `T`, which has 2 elements"),
    ("const T: readonly u32[] = [];", "n[i] = T[i];", "reads `T`, an empty array"),
];

#[test]
fn what_no_graphics_card_can_is_an_error() {
    let marked = "= note: `f` is marked `@gpu`";
    let mut wrong = vec![];
    for (before, body, want) in REFUSED {
        let got = std::panic::catch_unwind(|| err_in(before, body));
        let got = got.unwrap_or_else(|_| "no error".into());
        if !(got.contains(want) && got.contains(marked)) {
            wrong.push(format!("`{body}` should say {want:?}:\n{got}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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

#[test]
fn the_index_is_a_marked_u32() {
    let codes = printed(&ok_src(&format!(
        "{HEAD}import {{ index }} from \"velt/gpu\";\n@gpu\n\
         function f(n: u32, @index i: u32, xs: u32[], @g.index j: u32): void {{ xs[i] = n + j; }}\n\
         function main() {{ const c = gpuCode(f); }}\n"
    )));
    let parts: Vec<&str> = codes[0].split('\u{1}').collect();
    let marks: Vec<&str> = (0..4).map(|k| parts[5 + 5 * k + 3]).collect();
    assert_eq!(marks, ["", "i", "w", "i"]);
    let of = "`@index` applies to a parameter of a function marked `@gpu`";
    let got = err("function f(@g.index i: u32): void {}");
    assert!(got.contains(of), "{got}");
    let got = err("@gpu\nfunction f(@g.index i: i32): void {}");
    assert!(got.contains("`@index` applies to a `u32`"), "{got}");
}

#[test]
fn gpu_code_takes_a_marked_function_by_name() {
    let marked =
        "@gpu\nfunction f(a: f32): f32 { return a; }\nfunction p(a: f32): f32 { return a; }\n";
    for (call, want) in [
        ("gpuCode(p)", "`p` isn't marked `@gpu`"),
        (
            "gpuCode((a: f32): f32 => a)",
            "takes the name of a function marked `@gpu`",
        ),
        (
            "gpuCode()",
            "takes the name of a `@gpu` function and the target's name",
        ),
        ("gpuCode(f, \"metal\")", "target is written `\"wgsl\"`"),
        ("gpuCode<number>(f)", "leave the type argument out"),
        ("gpuCode", "`gpuCode` can't be used as a value"),
    ] {
        let got = err(&format!("{marked}const c = {call};"));
        assert!(got.contains(want), "{call}: {got}");
    }
    let got = err(&format!(
        "{marked}function o(): void {{ const f = 1; gpuCode(f); }}"
    ));
    assert!(
        got.contains("takes the name of a function marked `@gpu`"),
        "{got}"
    );
}

/// What each call of `gpuCode` in `p` gives, as velt/gpu's `gpuCodeOf` takes it, in the order of
/// the functions they stand in.
fn printed(p: &Program) -> Vec<String> {
    fn walk(e: &Expr, p: &Program, out: &mut Vec<String>) {
        if let ExprKind::Call { callee, args } = &e.kind {
            if let (Callee::Def(d, _), Some(a)) = (callee, args.first()) {
                let made = matches!(p.def(*d), Def::Fn(f) if f.name == "std/gpu/code::gpuCodeOf");
                if let (true, ExprKind::Lit(Lit::Str(s))) = (made, &a.kind) {
                    out.push(s.clone());
                }
            }
            args.iter().for_each(|a| walk(a, p, out));
        }
        if let ExprKind::Field { base, .. } = &e.kind {
            walk(base, p, out);
        }
    }
    let mut out = vec![];
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        for s in &f.body.block.stmts {
            match &s.kind {
                StmtKind::Let { init: Some(e), .. } | StmtKind::Expr(e) => walk(e, p, &mut out),
                StmtKind::Return(Some(e)) => walk(e, p, &mut out),
                _ => {}
            }
        }
    }
    out
}

const BOUNCE: &str = "const LOSS: f32 = 0.5;\n\
    function bounce(a: f32): f32 { return a < 0.0 ? -a * LOSS : a; }\n\
    @gpu\nfunction step(x: f32[], i: u32): void { x[i] = bounce(x[i]); }\n\
    function stepCode(): string { const c = gpuCode(step); return c.name; }\n";

/// Another `bounce` in the program, a `gpuCode` before and one behind, and lines moved:
/// the text of `step` stays the same to the byte.
#[test]
fn nothing_else_in_a_program_changes_a_text() {
    let main = "function main() {}\n";
    let alone = printed(&ok_src(&format!("{HEAD}{BOUNCE}{main}")));
    let other = "class Other {\n  static bounce(a: f32): f32 { return a * 0.25; }\n\
        \x20 static twice(a: f32): f32 { return Other.bounce(Other.bounce(a)); }\n}\n\
        @gpu\nfunction early(x: f32[], i: u32): void { x[i] = Other.twice(x[i]); }\n\
        function earlyCode(): string { const c = gpuCode(early); return c.name; }\n";
    let late = "@gpu\nfunction late(y: f32[], i: u32): void { y[i] = bounce(y[i]) + LOSS; }\n\
        function lateCode(): string { const c = gpuCode(late); return c.name; }\n";
    let among = printed(&ok_src(&format!("{HEAD}{other}{BOUNCE}{late}{main}")));
    assert_eq!((alone.len(), among.len()), (1, 3));
    assert_eq!(alone[0], among[1]);
    // One helper has one name wherever it is used; the other `bounce` has another.
    let name = |text: &str| {
        let at = text.find("fn bounce_").expect("the helper") + 3;
        text[at..].split('(').next().expect("a name").to_string()
    };
    assert_eq!(name(&among[1]), name(&among[2]));
    assert_ne!(name(&among[0]), name(&among[1]));
}

#[test]
fn a_changed_helper_changes_the_names_that_use_it() {
    let name = |src: &str| {
        let got = printed(&ok_src(&format!("{HEAD}{src}function main() {{}}\n")));
        got[0].split('\u{1}').nth(2).expect("a symbol").to_string()
    };
    let (now, then) = (name(BOUNCE), name(&BOUNCE.replace("0.5", "0.75")));
    assert!(now.starts_with("step_") && now.len() == 11, "{now}");
    assert_ne!(now, then);
}

#[test]
fn a_function_gpu_code_takes_is_no_value() {
    // As a value it could be called with one array for both, and `copy(a, b)` would be refused.
    let src = "function copy(to: f32[], from: readonly f32[], i: u32): void { to[i] = from[i]; }\n\
        @gpu\nfunction f(a: f32[], b: f32[], i: u32): void { copy(a, b, i); }\n\
        function main() { const c = gpuCode(f); }\n";
    assert_eq!(printed(&ok_src(&format!("{HEAD}{src}"))).len(), 1);
}
