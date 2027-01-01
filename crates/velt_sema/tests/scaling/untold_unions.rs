//! Calls of a `one<A, B>(a: A, b: B): A | B` where a union is expected, many in one function
//! (`body::expr::open_union_args`): one whose arguments show their own types is checked without
//! a try, which copies the function's locals, so all of them were quadratic in their number.

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

const FNS: &str = "function one<A, B>(a: A, b: B): A | B { return a; }
function field<A, B>(o: { a: A; b: B }): A | B { return o.a; }
function run<A, B>(f: () => A, g: () => B): A | B { return f(); }
function pair<A, B>(o: { a: A; b: B }): { a: A; b: B } { return o; }
type K = { k: \"k\"; n: number };
type L = { k: \"l\"; s: string };
";

/// How many of its locals a function copies whose `n` lines are `line` with its number for `#`.
fn copied(n: usize, line: &str) -> u64 {
    let lines: String = (0..n)
        .map(|i| format!("  const r{i}{}\n", line.replace('#', &i.to_string())))
        .collect();
    let src = format!(
        "{FNS}function main() {{\n  const str = \"s\" + X;\n  const num = str.length;\n{lines}}}\nconst X = \"x\";\n\
         const word = \"w\" + X;\nconst size = word.length;\n"
    );
    let [w] = counted_work(&load_src(&src), &|| [check_work().trial_locals]);
    w
}

#[test]
fn a_call_whose_arguments_show_their_types_is_not_tried() {
    let _serial = serial();
    for line in [
        ": number | string = one(str + \"#\", num + #);",
        ": string | number = one(str + \"#\", num + #);",
        ": number | string = one(num * #, `${num}#`);",
        ": number | string = one(str.slice(#), str.length);",
        ": number | string = run(() => { return str + \"#\"; }, () => { return num; });",
        ": string | number = run(() => num, () => `${str}#`);",
        ": number | string = one(word + \"#\", size + #);",
        ": number | string = run(() => { return word + \"#\"; }, () => { return size + #; });",
        ": K | L = one({ k: \"k\", n: # }, { k: \"l\", s: str });",
        ": K | L = one({ k: \"l\", s: str }, { k: \"k\", n: # });",
    ] {
        let (small, large) = (copied(20, line), copied(80, line));
        assert_eq!(
            small, large,
            "`{line}`: locals copied for 20 and for 80 calls"
        );
    }
}

/// An object literal's fields are tried for any generic call; no more for one of these.
#[test]
fn an_object_literal_of_such_a_call_is_tried_as_for_any_other() {
    let _serial = serial();
    for (of, arg) in [
        ("number | string", "{ a: num + #, b: str + \"#\" }"),
        ("string | number", "{ a: num + #, b: str + \"#\" }"),
        ("boolean | number", "{ a: num > #, b: num }"),
        ("number | string", "{ a: word + \"#\", b: size + # }"),
    ] {
        let call = copied(40, &format!(": {of} = field({arg});"));
        let other = copied(40, &format!(" = pair({arg});"));
        assert!(
            call <= other,
            "`{arg}` for `{of}`: {call} locals copied, {other} for another call"
        );
    }
}

/// Calls in the arms of calls, each of which may give `null` or `undefined` beside what is expected:
/// an arm is tried once for what it may give, not again in every check of the calls around it.
#[test]
fn nested_arms_are_tried_once_per_level() {
    let _serial = serial();
    let checks = |depth: usize| {
        let arms = "match({ x: () => ".repeat(depth);
        let ends = ", y: () => null })".repeat(depth);
        let loaded = load_src(&format!(
            "type Here = string | null;\ntype Child = Child[] | Here;\nfunction here(): Here {{ return \"a\"; }}\n\
             function match<R>(a: {{ x: () => R; y: () => R }}): R | undefined {{ return a.x(); }}\n\
             function show(c: Child | undefined): void {{ console.log(c); }}\n\
             show({arms}here(){ends});\n"
        ));
        let start = check_work().expr_checks;
        let (_, diags) = loaded.check();
        assert!(diags.is_empty(), "depth {depth}: {diags:?}");
        check_work().expr_checks - start
    };
    let [a, b, c] = [4, 8, 16].map(checks);
    // (A level more is checked with the levels in it once more: four times as many for twice the depth.)
    assert!(c - b <= 5 * (b - a), "{a}, {b}, {c}");
}
