//! What is read of a module that is only written as JavaScript (`ParseOptions::for_js`), and that
//! a module of a program is refused the same.

use velt_common::FileId;
use velt_syntax::ast::*;
use velt_syntax::{parse_with, ParseOptions};

fn parse(src: &str, for_js: bool) -> (Module, Vec<String>) {
    let options = ParseOptions {
        for_js,
        ..Default::default()
    };
    let parsed = parse_with(FileId(0), src, &options);
    let messages = parsed.diags.iter().map(|d| d.message.clone()).collect();
    (parsed.module, messages)
}

/// The value of the module's first exported variable.
fn value(src: &str) -> Expr {
    let (module, errors) = parse(src, true);
    assert_eq!(errors, Vec::<String>::new(), "{src}");
    let init = module.items.into_iter().find_map(|i| match i.kind {
        ItemKind::Var(v) => v.init,
        _ => None,
    });
    init.expect("a value")
}

#[test]
fn a_program_is_refused_them() {
    for (src, message) in [
        (
            "export const m = import(\"m\");",
            "dynamic `import()` is not supported",
        ),
        (
            "export const n = 10n;",
            "invalid suffix `n` for number literal",
        ),
        (
            "export const n = 0x1fn;",
            "invalid suffix `n` for integer literal",
        ),
        (
            "export const f = [class {}];",
            "expected expression, found `class`",
        ),
        (
            "export type M = typeof import(\"m\");",
            "`typeof import(...)` of a whole module is not supported yet (#936)",
        ),
        (
            "export const a = new (f())(1);",
            "expected identifier, found `(`",
        ),
        ("#!/usr/bin/env node\n", "unexpected character `#`"),
    ] {
        let (_, errors) = parse(src, false);
        assert_eq!(errors.first().map(String::as_str), Some(message), "{src}");
        assert_eq!(parse(src, true).1, Vec::<String>::new(), "{src}");
    }
}

#[test]
fn import_is_a_call_of_that_name() {
    let e = value("export const m = import(\"./page\");");
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        panic!("{e:?}")
    };
    assert!(matches!(&callee.kind, ExprKind::Ident(i) if i.name == "import"));
    assert!(matches!(&args[0].kind, ExprKind::Lit(Lit::Str(s)) if s == "./page"));
}

#[test]
fn a_bigint_keeps_its_suffix_at_any_size() {
    for src in [
        "10n",
        "0x1fn",
        "999999999999999999999999999999999999999999n",
    ] {
        let e = value(&format!("export const n = {src};"));
        assert!(
            matches!(&e.kind, ExprKind::Lit(Lit::Int { suffix: Some(s), .. }) if s == "n"),
            "{e:?}"
        );
    }
    let (_, errors) = parse("export const n = 1.5n;", true);
    assert_eq!(errors, ["invalid suffix `n` for float literal"]);
}

#[test]
fn a_class_expression_is_a_class_in_a_block_of_its_own() {
    for (src, name) in [
        ("export const C = class { a = 1 };", ""),
        ("export const C = class D<T> extends B<T> {};", "D"),
        ("export const C = class extends B {};", ""),
    ] {
        let e = value(src);
        let ExprKind::Arrow {
            body: ArrowBody::Block(b),
            ..
        } = &e.kind
        else {
            panic!("{e:?}")
        };
        assert_eq!(b.span, e.span);
        let StmtKind::Item(item) = &b.stmts[0].kind else {
            panic!("{b:?}")
        };
        assert!(matches!(&item.kind, ItemKind::Class(c) if c.name.name == name));
    }
}

/// The tokens as the parser read them: a text, a regular expression and a run of JSX text are one
/// each, and only white space and comments lie between two.
#[test]
fn the_tokens_of_a_module_are_as_its_parser_read_them() {
    let src = "const a = <p t=\"x  y\">it's  // text</p>; // note\nconst r = /a  \\/\\/ b/g, s = 'c  /* d */';\n";
    let options = ParseOptions {
        tsx: true,
        for_js: true,
        ..Default::default()
    };
    let tokens = velt_syntax::token_ranges_as(src, &options);
    let texts: Vec<&str> = tokens
        .iter()
        .map(|t| &src[t.start as usize..t.end as usize])
        .collect();
    for whole in [
        "\"x  y\"",
        "it's  // text",
        "/a  \\/\\/ b/g",
        "'c  /* d */'",
    ] {
        assert!(texts.contains(&whole), "{whole}: {texts:?}");
    }
    let mut at = 0;
    for t in &tokens {
        let between = &src[at..t.start as usize];
        assert!(
            between.trim().is_empty() || between.trim() == "// note",
            "{between:?}"
        );
        at = t.end as usize;
    }
}
