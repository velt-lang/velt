//! `console.log("%j", x)` names `JSON` (#3662): sema writes the `%j` argument as
//! `JSON.stringify(x)` (velt_sema `body/expr/console_format.rs`, through std's `jsonText`), so a
//! module whose `console.*` call has a format string literal with a `%j` that takes an argument
//! loads the `JSON` global. Sema formats a constant initialized with a string literal, or a
//! variable of a string literal type, as that literal (#4542), which the syntax doesn't always
//! show (the literal may be in a type, or in another module): a `console.*` call whose format
//! string is not a literal loads `JSON` when the module has any string literal, in its code or
//! its types, with a `%j` that takes an argument.

use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

/// Whether `module` calls `console.<method>` with a string literal first whose `%j` takes one
/// of the arguments after it (`velt_sema::console_format::split`: not `%%j`), or with another
/// first argument while a string literal of the module has such a `%j` (module docs).
pub(super) fn has_console_json(module: &ast::Module) -> bool {
    #[derive(Default)]
    struct Find {
        /// A literal format string's `%j` takes an argument.
        literal: bool,
        /// A `console.*` call with more than one argument has a first that is no literal.
        named: bool,
        /// A string literal elsewhere has a `%j` that takes an argument.
        text: bool,
    }
    impl<'a> Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Lit(ast::Lit::Str(s)) = &e.kind {
                self.text |= takes_json(s, usize::MAX);
                return;
            }
            let ast::ExprKind::Call { callee, args, .. } = &e.kind else {
                return;
            };
            let ast::ExprKind::Member { object, .. } = &callee.kind else {
                return;
            };
            let console = matches!(&object.kind, ast::ExprKind::Ident(id) if id.name == "console");
            let Some((first, more)) = args.split_first().filter(|_| console) else {
                return;
            };
            match string_literal(first) {
                Some(fmt) => self.literal |= takes_json(fmt, more.len()),
                None => self.named |= !more.is_empty(),
            }
        }

        fn ty(&mut self, t: &'a ast::TypeExpr) {
            if let ast::TypeExprKind::Literal(ast::SignedLit {
                lit: ast::Lit::Str(s),
                ..
            }) = &t.kind
            {
                self.text |= takes_json(s, usize::MAX);
            }
        }
    }
    let mut find = Find::default();
    visit::walk_module(module, &mut find);
    find.literal || (find.named && find.text)
}

/// Whether the format string `fmt` has a `%j` that takes one of `args` arguments.
fn takes_json(fmt: &str, args: usize) -> bool {
    velt_sema::console_format::split(fmt, args).is_some_and(|s| {
        (s.pieces.iter()).any(|p| matches!(p, velt_sema::console_format::Piece::Arg(b'j', _)))
    })
}

/// The text of `e` when it is a string literal (in parentheses or not).
fn string_literal(e: &ast::Expr) -> Option<&str> {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(s),
        ast::ExprKind::Paren(x) => string_literal(x),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use velt_common::SourceMap;

    fn needs_json(src: &str) -> bool {
        let mut sm = SourceMap::new();
        let file = sm.add(Path::new("m.velt"), src.to_string());
        let (module, diags) = velt_syntax::parse_file(file, sm.get(file).text());
        assert!(diags.is_empty(), "{diags:?}");
        has_console_json(&module)
    }

    #[test]
    fn a_literal_format_string() {
        assert!(needs_json(r#"console.log("%j", 1);"#));
        assert!(!needs_json(r#"console.log("%%j", 1);"#));
        assert!(!needs_json(r#"console.log("%j");"#));
        assert!(!needs_json(r#"console.log("%s", "%j");"#));
    }

    #[test]
    fn a_format_string_in_a_constant_or_a_literal_type() {
        // A constant of a string literal (console_format_const.velt: it failed to build with std
        // loaded up front, where `JSON` was not loaded for it).
        assert!(needs_json(
            "const LINE = \"%s has %d items: %j\";\nfunction main(): void { console.log(LINE, \"cart\", 3, { a: 1 }); }"
        ));
        assert!(needs_json(
            "function f(fmt: \"n=%j\"): void { console.log(fmt, 1); }"
        ));
        // No `%j` that takes an argument, or no call that could format with one.
        assert!(!needs_json(
            "const LINE = \"%s\";\nfunction main(): void { console.log(LINE, 1); }"
        ));
        assert!(!needs_json(
            "const LINE = \"%j\";\nfunction main(): void { console.log(LINE); }"
        ));
        assert!(!needs_json(
            "const LINE = \"%%j\";\nfunction main(): void { console.log(LINE, 1); }"
        ));
    }
}
