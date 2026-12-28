//! What a module's code has that loads `RegExp` or `Proxy` without naming it (`super::names_global`),
//! found by one walk: nearly every program's source has a word that makes the loader ask.

use velt_syntax::ast;
use velt_syntax::visit::{self, Both, Visit};

use super::run_time_accessors;

#[derive(Clone, Copy)]
pub(crate) struct Holds {
    /// A `new RegExp(…)` (what the parser makes of a regex literal).
    pub(super) regex: bool,
    /// A literal `null` or `undefined` asserted non-null (`null!`) or cast to a type written without
    /// a nothing (`null as any`, `null as Foo`; not `null as Foo | null`).
    pub(super) nothing_slot: bool,
    /// An object literal that may have an accessor whose key is known only at run time
    /// ([`run_time_accessors`]).
    pub(super) run_time_accessor: bool,
}

impl Holds {
    pub(super) fn of(module: &ast::Module) -> Holds {
        let mut found = Both(Find::default(), run_time_accessors::Find::default());
        visit::walk_module(module, &mut found);
        Holds {
            regex: found.0.regex,
            nothing_slot: found.0.nothing_slot,
            run_time_accessor: found.1.may_have_one(module),
        }
    }
}

#[derive(Default)]
struct Find {
    regex: bool,
    nothing_slot: bool,
}

impl<'a> Visit<'a> for Find {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::New { class, .. } => {
                if let ast::TypeExprKind::Named { path, .. } = &class.kind {
                    self.regex |= matches!(path.as_slice(), [id] if id.name == "RegExp");
                }
            }
            ast::ExprKind::NonNull(inner) => self.nothing_slot |= nothing(inner),
            ast::ExprKind::Cast { expr, ty } => {
                self.nothing_slot |= nothing(expr) && !names_nothing(ty);
            }
            _ => {}
        }
    }
}

fn nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => nothing(inner),
        ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) => true,
        _ => false,
    }
}

fn names_nothing(t: &ast::TypeExpr) -> bool {
    match &t.kind {
        ast::TypeExprKind::Union(parts) => parts.iter().any(names_nothing),
        ast::TypeExprKind::Null | ast::TypeExprKind::Undefined => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One walk finds each of the three for itself.
    #[test]
    fn each_is_found_on_its_own() {
        let holds = |text: &str| {
            let (module, errors) = velt_syntax::parse_file(velt_common::FileId(0), text);
            assert!(errors.is_empty(), "{text}: {errors:?}");
            let h = Holds::of(&module);
            [h.regex, h.nothing_slot, h.run_time_accessor]
        };
        for (n, text) in [
            (0, "const r = /ab+c/;"),
            (0, "function f() { return new RegExp(\"a\"); }"),
            (1, "class A { next: A = null!; }"),
            (1, "function f() { return (null) as any; }"),
            (1, "const s = undefined as string;"),
            (
                2,
                "function f(k: string) { return { get [k]() { return 1; } }; }",
            ),
            (
                2,
                "function f() { return { get [\"a\" + 1]() { return 1; } }; }",
            ),
        ] {
            let mut only = [false; 3];
            only[n] = true;
            assert_eq!(holds(text), only, "{text}");
        }
        for text in [
            "const s = null as string | null;",
            "const K = \"k\"; const o = { get [K]() { return 1; } };",
            "class RegExps {} const r = new RegExps();",
        ] {
            assert_eq!(holds(text), [false; 3], "{text}");
        }
    }
}
