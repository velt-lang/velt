//! An object literal with a getter or setter whose key is known only at run time (#6005), which
//! sema makes a proxy of a record (velt_sema's `body/expr/run_time_accessors.rs`).

use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

/// May the text `src` have an accessor with its key in brackets: `get` or `set` and a `[` after
/// it? Asked first, as nearly no module has one and [`has_run_time_accessor`] walks all of it. A
/// comment or a character beyond ASCII between the two counts as one.
pub(super) fn may_have(src: &str) -> bool {
    ["get", "set"].iter().any(|word| {
        src.match_indices(word).any(|(at, _)| {
            let after = src[at + word.len()..].bytes();
            let next = after
                .into_iter()
                .find(|b| !b.is_ascii_whitespace() && *b != 0x0b);
            next.is_some_and(|b| matches!(b, b'[' | b'/') || !b.is_ascii())
        })
    })
}

/// Whether `module` may hold such a literal: an accessor whose key is an expression, or a `[key]`
/// that names no constant of a known value and no enum the module declares at its top, or whose
/// name a function of the module declares again. (An imported one may be known to sema: then
/// `Proxy` is loaded, and nothing uses it.)
pub(super) fn has_run_time_accessor(module: &ast::Module) -> bool {
    let mut find = Find::default();
    visit::walk_module(module, &mut find);
    find.expression
        || find.roots.iter().any(|root| {
            !declares(module, root) || find.params.contains(root) || find.local(module, root)
        })
}

#[derive(Default)]
struct Find<'a> {
    /// An accessor has an expression as its key.
    expression: bool,
    /// The first names of the accessors' `[key]`s and `[E.A]`s.
    roots: Vec<&'a str>,
    /// The names of the parameters.
    params: Vec<&'a str>,
    /// The names of the variables, the module's own included.
    vars: Vec<&'a str>,
}

impl<'a> Visit<'a> for Find<'a> {
    fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
        for p in &sig.params {
            names(&p.name, p.pattern.as_ref(), &mut self.params);
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        pattern_names(&v.pattern, &mut self.vars);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Arrow { params, .. } => {
                for p in params {
                    names(&p.name, p.pattern.as_ref(), &mut self.params);
                }
            }
            ast::ExprKind::Object(props) => props.iter().for_each(|p| self.property(p)),
            _ => {}
        }
    }
}

impl<'a> Find<'a> {
    fn property(&mut self, p: &'a ast::ObjectProp) {
        match p {
            ast::ObjectProp::KeyValue(k, v) if k.name.starts_with('[') && is_accessor(v) => {
                let root = k.name.trim_matches(['[', ']']).split('.').next();
                self.roots.extend(root);
            }
            ast::ObjectProp::Spread(e) => {
                if let Some((ast::COMPUTED_KEY_FN, [_, v])) = call(e) {
                    self.expression |= is_accessor(v);
                }
            }
            _ => {}
        }
    }

    /// Is a variable named `name` declared elsewhere than at the module's top?
    fn local(&self, module: &'a ast::Module, name: &str) -> bool {
        let mut top = vec![];
        for i in &module.items {
            if let ast::ItemKind::Var(v) = &i.kind {
                pattern_names(&v.pattern, &mut top);
            }
        }
        let count = |of: &[&str]| of.iter().filter(|n| **n == name).count();
        count(&self.vars) > count(&top)
    }
}

/// The names a parameter declares: its own, or its pattern's.
fn names<'a>(name: &'a ast::Ident, p: Option<&'a ast::Pattern>, out: &mut Vec<&'a str>) {
    match p {
        Some(p) => pattern_names(p, out),
        None => out.push(&name.name),
    }
}

fn pattern_names<'a>(p: &'a ast::Pattern, out: &mut Vec<&'a str>) {
    match &p.kind {
        ast::PatternKind::Ident(n) => out.push(&n.name),
        ast::PatternKind::Wildcard => {}
        ast::PatternKind::Object { fields, rest } => {
            fields.iter().for_each(|(_, p)| pattern_names(p, out));
            out.extend(rest.iter().map(|r| r.name.as_str()));
        }
        ast::PatternKind::Array { elems, rest } => {
            elems.iter().for_each(|p| pattern_names(p, out));
            out.extend(rest.iter().map(|r| r.name.as_str()));
        }
        ast::PatternKind::Default { pattern, .. } => pattern_names(pattern, out),
    }
}

/// Does the module declare a constant of a known value or an enum named `name` at its top?
fn declares(module: &ast::Module, name: &str) -> bool {
    module.items.iter().any(|i| match &i.kind {
        ast::ItemKind::Var(v) => {
            v.kind == ast::VarKind::Const
                && matches!(&v.pattern.kind, ast::PatternKind::Ident(n) if n.name == name)
                && v.init.as_ref().is_some_and(known_value)
        }
        ast::ItemKind::Enum(e) => e.name.name == name,
        _ => false,
    })
}

/// Is `e` a literal or a new symbol (`Symbol("k")`, `Symbol.for("k")`)?
fn known_value(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Call { callee, .. } => match &callee.kind {
            ast::ExprKind::Ident(f) => f.name == "Symbol",
            ast::ExprKind::Member { object, .. } => {
                matches!(&object.kind, ast::ExprKind::Ident(o) if o.name == "Symbol")
            }
            _ => false,
        },
        _ => false,
    }
}

/// The name and the arguments of the call `e`.
fn call(e: &ast::Expr) -> Option<(&str, &[ast::Expr])> {
    match &e.kind {
        ast::ExprKind::Call { callee, args, .. } => match &callee.kind {
            ast::ExprKind::Ident(f) => Some((f.name.as_str(), args)),
            _ => None,
        },
        _ => None,
    }
}

/// Is `v` the value the parser gives a getter or setter?
fn is_accessor(v: &ast::Expr) -> bool {
    call(v).is_some_and(|(f, _)| f == ast::OBJECT_GET_FN || f == ast::OBJECT_SET_FN)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use velt_common::SourceMap;

    use super::super::{makes_proxy, names_global, Words};

    #[test]
    fn a_literal_with_a_run_time_accessor_key_makes_a_proxy() {
        let makes = |src: &str| {
            let mut sm = SourceMap::new();
            let file = sm.add(Path::new("m.velt"), src.to_string());
            let (module, _) = velt_syntax::parse_file(file, sm.get(file).text());
            let words = Words::of(src);
            let global = names_global(&words, &module, "Proxy", || true);
            assert_eq!(global, makes_proxy(&words, &module), "{src}");
            assert_eq!(
                global,
                super::has_run_time_accessor(&module),
                "the text of {src}"
            );
            global
        };
        assert!(makes(
            "const f = (k: string) => ({ get [k]() { return 1; } });\n"
        ));
        assert!(makes("const o = { set [\"a\" + 1](v: any) {} };\n"));
        // The name of a constant declared again: a parameter, a pattern's, a local.
        for f in [
            "function f(k: string) { return { get [k]() { return 1; } }; }",
            "const f = ({ k }: any) => ({ get [k]() { return 1; } });",
            "function f() { const k = g(); return { get [k]() { return 1; } }; }",
        ] {
            assert!(makes(&format!("const k = \"top\";\n{f}\n")));
        }
        assert!(makes(
            "const later = String(1);\nconst o = { get [later]() { return 1; } };\n"
        ));
        // What may stand between the word and its key.
        for between in [
            "",
            "\n\t",
            " /* c */ ",
            " // c\n",
            "\u{a0}",
            "\u{feff}\r\n",
            "\u{c}",
        ] {
            assert!(makes(&format!(
                "const f = (k: string) => ({{ set{between}[k](v: any) {{}} }});\n"
            )));
        }
        assert!(!makes(
            "const K = \"a\";\nconst S = Symbol(\"s\");\nenum E { A = \"a\" }\nconst o = { get [K]() { return 1; }, get [S]() { return 1; }, get [E.A]() { return 1; }, get b() { return 1; }, [K + 1]: 2 };\n"
        ));
    }
}
