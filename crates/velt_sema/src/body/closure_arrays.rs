//! `const [f, g] = [(x) => … g(…) …, (n) => … f(…) …];` (#4418): an array literal of closures
//! destructured into names, element by element, is the declarations `const f = …; const g = …;`
//! of a block. The closures can then use each other's names as closures in declarations of their
//! own do (`forward_consts`), and each name has its closure's own type, as TypeScript gives the
//! names of such a destructuring. Making a closure runs no code and reads no name, so evaluating
//! the elements one by one, each bound before the next is made, is what JavaScript does with
//! the array.
//!
//! Only that shape: a `const` or `let` without a type, an array pattern of plain names (no
//! holes, defaults, nested patterns or rest) and an array literal of as many arrows or function
//! expressions (no spread). Anything else is checked as written.

use std::borrow::Cow;

use velt_syntax::ast;

/// `stmts` with each declaration of that shape (module docs) replaced by one declaration per
/// name, in order; `stmts` itself when there is none.
pub(super) fn split(stmts: &[ast::Stmt]) -> Cow<'_, [ast::Stmt]> {
    if !stmts.iter().any(|s| parts(s).is_some()) {
        return Cow::Borrowed(stmts);
    }
    let mut out = Vec::with_capacity(stmts.len() + 1);
    for s in stmts {
        match parts(s) {
            Some((v, names, closures)) => {
                for (p, e) in names.iter().zip(closures) {
                    let decl = ast::VarDecl {
                        kind: v.kind,
                        pattern: (*p).clone(),
                        ty: None,
                        init: Some(e.clone()),
                        span: p.span.to(e.span),
                        c_const: false,
                        c_global: None,
                    };
                    out.push(ast::Stmt {
                        kind: ast::StmtKind::Var(decl),
                        span: s.span,
                    });
                }
            }
            None => out.push(s.clone()),
        }
    }
    Cow::Owned(out)
}

/// The declaration `s`, its names' patterns and the closures they get, when `s` has the shape
/// of the module docs.
fn parts(s: &ast::Stmt) -> Option<(&ast::VarDecl, Vec<&ast::Pattern>, Vec<&ast::Expr>)> {
    let ast::StmtKind::Var(v) = &s.kind else {
        return None;
    };
    if !matches!(v.kind, ast::VarKind::Const | ast::VarKind::Let)
        || v.ty.is_some()
        || v.c_const
        || v.c_global.is_some()
    {
        return None;
    }
    let ast::PatternKind::Array { elems, rest: None } = &v.pattern.kind else {
        return None;
    };
    let mut init = v.init.as_ref()?;
    while let ast::ExprKind::Paren(inner) = &init.kind {
        init = inner;
    }
    let ast::ExprKind::Array(values) = &init.kind else {
        return None;
    };
    if elems.len() < 2 || elems.len() != values.len() {
        return None;
    }
    let names: Vec<&ast::Pattern> = elems
        .iter()
        .filter(|p| matches!(p.kind, ast::PatternKind::Ident(_)))
        .collect();
    let closures: Vec<&ast::Expr> = values.iter().filter(|e| closure(e)).collect();
    (names.len() == elems.len() && closures.len() == values.len()).then_some((v, names, closures))
}

/// Is `e` an arrow or a function expression (in parentheses or not)?
fn closure(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => true,
        ast::ExprKind::Paren(inner) => closure(inner),
        _ => false,
    }
}
