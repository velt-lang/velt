//! Regular expression literals: `/re/flags` where an operand may start, division elsewhere.

mod common;

use common::*;

#[test]
fn regex_literals_become_regexp_constructions() {
    let e = expr("/a[/]b\\/c/gi");
    let ExprKind::New { class, args } = &e.kind else {
        panic!("expected new RegExp, got {}", sx(&e))
    };
    assert_eq!(ty(class), "RegExp");
    assert_eq!(lit_str(&args[0]), "a[/]b\\/c");
    assert_eq!(lit_str(&args[1]), "gi");
    let e = expr("f(/x+/, y)");
    assert!(sx(&e).contains("new"), "{}", sx(&e));
}

#[test]
fn slash_after_an_operand_is_division() {
    for src in [
        "a / b / c",
        "(a + b) / 2",
        "xs[0] / 2",
        "f() / g() / h()",
        "1 / 2 / 3",
        "a! / b / c",
        "f(m.get(k)! / 4, 6 / 2)",
        "xs[0]! / 2 / 2",
        "a!! / 2 / 2",
        "a ! / 2 / 2",
        "f(g(1), (2)) ! / 2 / 2",
        "o.if(a)! / 2 / 2",
        "this! / 2 / 2",
        "g?.if(8)! / 2 / 2",
        "g.while(8)! / 2 / 2",
        "this.#p / 2 / 2",
        "this.#p! / 2 / 2",
        "o.for / 2 / 2",
        "o.for! / 2 / 2",
        "o?.in / 2 / 2",
        "o.case! / 2 / 2",
        "of / 2 / 2",
        "of! / 2 / 2",
        "a + of / 2 / 2",
        "from! / 2 / 2",
        "type / 2 / 2",
        "of / 2 / 3",
        "xs[of / 2] / of / 3",
    ] {
        let e = expr(src);
        assert!(!sx(&e).contains("new"), "{src}: {}", sx(&e));
    }
}

#[test]
fn slash_after_the_operator_not_is_a_regex() {
    for src in [
        "!/a/.test(s)",
        "a && !/a/.test(s)",
        "!!/a/.test(s)",
        "f(!/a/.test(s))",
        "a ? !/a/.test(s) : b",
    ] {
        let e = expr(src);
        assert!(sx(&e).contains("new"), "{src}: {}", sx(&e));
    }
}

#[test]
fn slash_after_not_that_starts_a_statement_is_a_regex() {
    for src in [
        "if (a) !/b/.test(s) || f();",
        "if((a)&&b(c))!/b/.test(s)||f();",
        "while (a) !/b/.test(s) || f();",
        "for (const a of b) !/b/.test(s) || f();",
        "if (a) { f(); } !/b/.test(s) || f();",
        "a\n!/b/.test(s) || f();",
        "switch (true) { case !/b/.test(s): f(); }",
        "switch (s) { case /b/.source: f(); }",
        "for (const c of !/b/.test(s) ? x : y) f();",
        "for (const c of /b/.exec(s) ?? []) f();",
        "for (const of of /b/.exec(s) ?? []) f();",
        "for (const c\nof /b/.exec(s) ?? []) f();",
        "for await (const { a = [1] } of /b/.exec(s) ?? []) f();",
        "for (const [a, b] of /b/.exec(s) ?? []) f();",
        "for (const { a } of !/b/.test(s) ? x : y) f();",
        "a in /b/;",
    ] {
        let shown = format!("{:?}", parse_ok(&format!("function main() {{ {src} }}")));
        assert!(shown.contains("RegExp"), "{src}");
    }
}

fn lit_str(e: &Expr) -> &str {
    match &e.kind {
        ExprKind::Lit(Lit::Str(s)) => s,
        _ => panic!("expected a string literal"),
    }
}
