//! `@gpu` and `gpuCode` (docs/internals/design/gpu.md): that a mistake
//! is told once and with the way from the marked function, and the names in the printed text, which
//! nothing else in a program changes. The refusals and the printed texts are in the goldens
//! `tests/golden/std/gpu_*`.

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
    let got = err("function deepest(a: f32): f32 { return [a][0]; }\n\
         function deeper(a: f32): f32 { return deepest(a); }\n\
         @g.gpu\nfunction top(x: f32[]): void { x[0] = deeper(1.0); }");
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

/// The first part of what `gpuCodeOf` takes that is a parameter's (std/gpu/code.velt).
const FIRST: usize = 11;

#[test]
fn the_index_is_a_marked_u32() {
    let codes = printed(&ok_src(&format!(
        "{HEAD}import {{ index }} from \"velt/gpu\";\n@gpu\n\
         function f(n: u32, @index i: u32, xs: u32[], j: u32): void {{ xs[i] = n + j; }}\n\
         function main() {{ const c = gpuCode(f); }}\n"
    )));
    let parts: Vec<&str> = codes[0].split('\u{1}').collect();
    let marks: Vec<&str> = (0..4).map(|k| parts[FIRST + 5 * k + 3]).collect();
    assert_eq!(marks, ["", "i", "w1", ""]);
    let of = "`@index` applies to a parameter of a function marked `@gpu`";
    let got = err("function f(@g.index i: u32): void {}");
    assert!(got.contains(of), "{got}");
    let got = err("@gpu\nfunction f(@g.index i: i32): void {}");
    assert!(got.contains("`@index` applies to a `u32`"), "{got}");
}

/// The loop's name, symbol and count, and the marks of the `n` parameters of a printed function.
fn runs(code: &str, n: usize) -> (Vec<&str>, Vec<&str>) {
    let parts: Vec<&str> = code.split('\u{1}').collect();
    let marks = (0..n).map(|k| parts[FIRST + 5 * k + 3]).collect();
    (parts[5..8].to_vec(), marks)
}

#[test]
fn an_array_used_at_the_run_is_told_apart_from_a_table() {
    let src = "function get(xs: readonly f32[], at: u32): f32 { const k = at as i32; return xs[k]; }\n\
        @gpu\nfunction f(n: i32, y: f32[], a: readonly f32[], t: readonly f32[], none: readonly f32[]): void {\n\
        for (let k = 0; k < n; k++) { let j = k as u32; j += 1; y[k] = get(a, k as u32) + get(t, j) + t[k + 1]; } }\n\
        function main() { const c = gpuCode(f); }\n";
    let codes = printed(&ok_src(&format!("{HEAD}{src}")));
    let (of, marks) = runs(&codes[0], 5);
    assert_eq!(of, ["k", "k", "0"]);
    assert_eq!(marks, ["", "w1", "r1", "r0", "r0"]);
}

#[test]
fn an_array_has_several_elements_for_each_run() {
    let src = "const N: u32 = 4;\nfunction get(xs: readonly f32[], at: u32): f32 { return xs[at * 2 + 1]; }\n\
        @gpu\nfunction f(@g.index i: u32, a: f32[], b: readonly f32[], c: readonly f32[], d: f32[], e: readonly f32[]): void {\n\
        const k = i * N; a[k + 3] = b[i << 3] + b[i]; a[k + 2] = get(c, i * 3 + 1); d[k + 4] = e[(i as i32) * 5 + 4]; }\n\
        function main() { const c = gpuCode(f); }\n";
    let codes = printed(&ok_src(&format!("{HEAD}{src}")));
    // `c` at `(i * 3 + 1) * 2 + 1`; `d` at another run's.
    assert_eq!(runs(&codes[0], 6).1, ["i", "w4", "r8", "r6", "w0", "r5"]);
}

#[test]
fn a_chain_of_calls_with_many_numbers_ends() {
    let mut src = String::from("function f0(y: f32[], i: u32): void { y[i] = 1; }\n");
    for k in 1..=30 {
        let below = k - 1;
        src += &format!("function f{k}(y: f32[], i: u32): void {{ f{below}(y, i * 2); f{below}(y, i * 2 + 1); }}\n");
    }
    src += "@gpu\nfunction f(y: f32[]): void { for (let i: u32 = 0; i < y.length; i++) { f30(y, i); } }";
    assert!(err(&src).contains("this writes `y` at another place than `i`"));
}

#[test]
fn a_loop_is_split_only_in_the_function_that_is_run() {
    // Called by another, `fill` is the whole loop, and so is one that has nothing to write to.
    let src = "@gpu\nfunction fill(y: f32[]): void { for (let i: u32 = 0; i < y.length; i++) { y[i] = 1; } }\n\
        @gpu\nfunction wait(n: u32): void { for (let i: u32 = 0; i < n; i++) { } }\n\
        @gpu\nfunction both(z: f32[], n: u32): void { fill(z); wait(n); }\n\
        function main() { const a = gpuCode(fill); const b = gpuCode(wait); const c = gpuCode(both); }\n";
    let codes = printed(&ok_src(&format!("{HEAD}{src}")));
    assert_eq!(runs(&codes[0], 1), (vec!["i", "i", "0"], vec!["w1"]));
    assert!(!codes[0].contains("for ("), "{}", codes[0]);
    assert_eq!(runs(&codes[1], 1).0, ["", "", ""]);
    // `l`: it asks for the array's length.
    assert_eq!(runs(&codes[2], 2), (vec!["", "", ""], vec!["wl0", ""]));
    assert_eq!(codes[2].matches("for (").count(), 2, "{}", codes[2]);
}

/// `x as u8` is another number than `x` from 256 on, and `x as f32` from 2^24.
#[test]
fn a_conversion_that_loses_a_run_is_no_run() {
    let loops = |typed: &str, cond: &str, body: &str| {
        format!(
            "@gpu\nfunction f(y: f32[], x: readonly f32[]): void {{ \
             for (let i{typed} = 0; {cond}; i++) {{ {body} }} }}"
        )
    };
    let all = "i < y.length";
    for body in [
        "y[(i as u8) as u32] = 1;",
        "y[(i as i16) as u32] = 1;",
        "y[(i as f32) as u32] = 1;",
        "y[i] = x[(i as i32 as u8) as u32];",
        "y[i] = (i as u8) as f32;",
        "y[i] = (i as i8) as f32;",
    ] {
        let got = err(&loops("", all, body));
        assert!(got.contains("can't"), "{body}: {got}");
        let got = err(&loops(": u32", all, body));
        assert!(got.contains("can't"), "{body} with a `u32`: {got}");
    }
    for (typed, cond, want) in [
        ("", "(i as u8) < y.length", "has a loop that can't be split"),
        (": u8", all, "counts its loop with `i`, of type `u8`"),
        (": f32", all, "counts its loop with `i`, of type `f32`"),
    ] {
        let got = err(&loops(typed, cond, "y[0] = 1;"));
        assert!(got.contains(want), "{typed} {cond}: {got}");
    }
    // From 2^31 on the largest `i32` on the processor.
    let got = err(&loops("", all, "y[i] = ((i + 2147483647) as i32) as f32;"));
    assert!(got.contains("uses `i` as the `f64` it is"), "{got}");
    let below = loops("", all, "y[i] = ((i + 1073741824) as i32) as f32;");
    ok_src(&format!("{HEAD}{below}\nfunction main() {{}}\n"));
    // The same number each time.
    let kept = loops(
        "",
        all,
        "y[(i as i32) as u32] = x[i as i64] + (i as i64 as f32);",
    );
    ok_src(&format!("{HEAD}{kept}\nfunction main() {{}}\n"));
}

#[test]
fn a_loop_with_a_type_error_is_told_once() {
    let got = err("@gpu\nfunction f(y: f32[], n: i32): void { for (let i: u32 = 0; i < n; i++) { y[i] = 1; } }");
    assert!(got.contains("mismatched types"), "{got}");
    assert_eq!(got.matches("error:").count(), 1, "{got}");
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
            "takes the name of a `@gpu` function, the target's name and options",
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

/// A struct has its text's name, too: another field changes it, and what uses it.
#[test]
fn a_changed_struct_changes_the_names_that_use_it() {
    let src = "struct V { x: f32; y: f32 }\n\
        function mk(a: f32): V { return { x: a, y: 1 }; }\n\
        function other(a: f32): f32 { return a; }\n\
        @gpu\nfunction step(x: f32[], i: u32): void { x[i] = mk(x[i]).x + other(1); }\n\
        function code(): string { const c = gpuCode(step); return c.name; }\nfunction main() {}\n";
    let names = |src: &str| {
        let text = printed(&ok_src(&format!("{HEAD}{src}"))).remove(0);
        let name = |word: &str| {
            let at = text.find(word).expect(word) + word.len();
            text[at..at + 6].to_string()
        };
        ["struct V_", "fn mk_", "fn step_", "fn other_"].map(name)
    };
    let now = names(src);
    let then = names(&src.replace("y: f32 }", "y: i32 }"));
    for k in 0..3 {
        assert_ne!(now[k], then[k], "{now:?} {then:?}");
    }
    assert_eq!(now[3], then[3]);
}

/// A call no graphics card has is named as it is written, whatever std made of it.
#[test]
fn a_call_of_the_processors_is_named() {
    for (call, name) in [
        ("x[0] = performance.now() as f32;", "performance.now"),
        ("const t = Date.now();", "Date.now"),
        ("const y = x.map((a) => a);", "x.map"),
        ("const y = x.slice(1).concat(x);", "concat"),
        ("const y = Object.keys({});", "Object.keys"),
        ("if (x.includes(1)) { x[0] = 1; }", "x.includes"),
    ] {
        let got = err_in("", call);
        let want = format!("calls `{name}`, which only the processor has");
        assert!(got.contains(&want), "{call}: {got}");
        assert_eq!(got.matches("error:").count(), 1, "{got}");
    }
}

#[test]
fn a_code_is_of_its_functions_type() {
    let src = "@gpu\nfunction f(x: f32[], k: f32): void { x[0] = k; }\n\
        function run(c: g.GpuCode<(x: f32[], k: u32) => void>): void {}\n";
    for call in ["run(gpuCode(f));", "const c = gpuCode(f); run(c);"] {
        let got = err(&format!("{src}function o(): void {{ {call} }}"));
        let want = "expected GpuCode<(f32[], u32) => void>, found GpuCode<(f32[], f32) => void>";
        assert!(
            got.contains("mismatched types") && got.contains(want),
            "{call}: {got}"
        );
        assert!(!got.contains("TypeScript allows"), "{call}: {got}");
    }
    let any = "function show(c: g.GpuCode<any>): void {}\nfunction main() { show(gpuCode(f)); }\n";
    ok_src(&format!("{HEAD}{src}{any}"));
}

#[test]
fn a_conversion_that_changes_a_number_is_kept_or_refused() {
    let table = "const LESS: i32 = -7;";
    for body in [
        "n[i as u8] = 1;",
        "n[i] = n[(i as u16) as u32];",
        "if ((i as u8) < x.length) { n[i] = 2; }",
        "if ((x.length as i16) > 4) { n[i] = 6; }",
        "const s = i as i32; if ((s as u64) > (i as u64)) { n[i] = 3; }",
        "const s = i as i32; if ((s as usize) > x.length) { n[i] = 4; }",
        "if ((LESS as usize) > x.length) { n[i] = 4; }",
    ] {
        let got = err_in(table, body);
        assert!(
            got.contains("this can't run on the graphics card"),
            "{body}: {got}"
        );
    }
    let kept = "const s = i as i32; n[s] = 1; n[s as usize] = 2; n[s as i64] = 3; \
        n[(i as i64) as usize] = x.length as i64 as u32; if ((s as i64) < (i as i64)) { n[i] = 4; }";
    ok_src(&format!(
        "{HEAD}@gpu\nfunction f(x: f32[], n: u32[], i: u32): void {{ {kept} }}\nfunction main() {{}}\n"
    ));
}

#[test]
fn a_helper_is_known_while_compiling() {
    // A constant of the module that holds a function is one; what may be another later isn't.
    ok_src(&format!(
        "{HEAD}const half = (x: f32) => x / 2;\nconst same = half;\n\
         @gpu\nfunction f(x: f32[]): void {{ x[0] = half(x[0]) + same(x[1]); }}\nfunction main() {{}}\n"
    ));
    let changes = "let half = (x: f32): f32 => x / 2;\nfunction g(): void { half = (x) => x; }";
    let chosen = "const half = Math.random() > 0.5 ? (x: f32): f32 => x : (x: f32): f32 => x / 2;";
    for before in [changes, chosen] {
        let got = err_in(before, "x[i] = half(x[i]);");
        assert!(
            got.contains("`f` calls a function value"),
            "{before}: {got}"
        );
        assert!(got.contains("write it as a `function`"), "{before}: {got}");
    }
    let got = err_in(
        "const once = (x: f32): f32 => { console.log(x); return x; };",
        "x[i] = once(x[i]);",
    );
    assert!(
        got.contains("`once` prints") && got.contains("called from `f`"),
        "{got}"
    );
    let got = err_in(
        "const down = (x: f32): f32 => x > 0 ? down(x - 1) : x;",
        "x[i] = down(x[i]);",
    );
    assert!(got.contains("`down` calls itself"), "{got}");
    let named = "function plain(x: f32, k: f32 = 2): f32 { return x * k; }\nconst half = plain;";
    let arrow = |params: &str| format!("const half = ({params}): f32 => x;");
    for before in [
        &arrow("x: f32, k: f32 = 0.5"),
        &arrow("x: f32, k?: f32"),
        named,
    ] {
        for args in ["x[i]", "x[i], 2"] {
            let got = err_in(before, &format!("x[i] = half({args});"));
            let want = "that holds a function with a default or optional parameter";
            assert!(got.contains(want), "{before}: {got}");
            assert_eq!(got.matches("error:").count(), 1, "{got}");
        }
    }
}

#[test]
fn an_optional_parameter_is_told_once() {
    let got = err("@gpu\nfunction f(x: f32[], k?: u32): void { x[0] = 1; }");
    assert!(
        got.contains("`f` has a parameter that is of type `u32 | undefined`"),
        "{got}"
    );
    assert_eq!(got.matches("error:").count(), 1, "{got}");
}

#[test]
fn a_code_holds_its_function() {
    // It can be called with one array for both, which `copy` has to allow for, however deep.
    let src = "function copy(to: f32[], from: readonly f32[], i: u32): void { to[i] = from[i]; }\n\
        function deep(to: f32[], from: readonly f32[], i: u32): void { copy(to, from, i); }\n\
        @gpu\nfunction f(a: f32[], b: f32[], i: u32): void { deep(a, b, i); }\n\
        function main() { const x: f32[] = [1]; const c = gpuCode(f); c.call(x, x, 0); }\n";
    assert_eq!(printed(&ok_src(&format!("{HEAD}{src}"))).len(), 1);
}
