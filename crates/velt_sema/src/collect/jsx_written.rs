//! The second body of a component whose JSX can be written straight to the output of its runtime
//! (`body/expr/jsx/write.rs`): `function Row(props) { return <li/>; }` is also declared as `Row (JSX
//! out)(props, <out>): void`, under a name no source can spell, when the runtime exports
//! `jsxWritten`. Its `return <li/>;` writes. Only a call from other written JSX reaches it.

use velt_common::Span;
use velt_syntax::ast;

use super::ItemDefs;
use crate::body::expr::jsx::holds_jsx;
use crate::ctx::Ctx;

/// The output's parameter where the source names none.
pub(crate) const OUT_PARAM: &str = "(JSX out)";

/// The name component `name`'s writing body is bound under.
pub(crate) fn written_name(name: &str) -> String {
    format!("{name} (JSX out)")
}

/// Declares the writing body of `item` of module `m`, if it is such a component.
pub(super) fn declare<'m>(cx: &mut Ctx<'m>, m: usize, item: &'m ast::Item, items: &mut ItemDefs) {
    let ast::ItemKind::Function(f) = &item.kind else {
        return;
    };
    let s = &f.sig;
    let plain = !s.is_async && !s.is_generator && !s.is_unsafe && f.overloads.is_empty();
    let made = s.params.last().is_some_and(|p| p.name.name == OUT_PARAM);
    if !plain || made || s.params.len() > 1 || !s.name.name.starts_with(char::is_uppercase) {
        return;
    }
    if !writes(cx, m) || !f.body.stmts.iter().any(returns_jsx) {
        return;
    }
    let at = Span::new(s.name.span.file, s.name.span.lo, s.name.span.lo);
    let id = |name: &str| ast::Ident {
        name: name.to_string(),
        span: at,
    };
    let named = |path: Vec<ast::Ident>| ast::TypeExpr {
        kind: ast::TypeExprKind::Named { path, args: vec![] },
        span: at,
    };
    let mut f = f.clone();
    f.sig.name.name = written_name(&s.name.name);
    f.sig.ret = Some(named(vec![id("void")]));
    f.sig.params.push(ast::Param {
        name: id(OUT_PARAM),
        pattern: None,
        ty: named(vec![id("JSX"), id("Out")]),
        default: None,
        decorators: vec![],
        optional: false,
        rest: false,
        span: at,
    });
    let item = Box::leak(Box::new(ast::Item {
        kind: ast::ItemKind::Function(f),
        exported: false,
        span: item.span,
    }));
    super::declare::declare_item(cx, m, item, items);
}

/// Does the JSX runtime of module `m` export `jsxWritten`?
fn writes(cx: &Ctx, m: usize) -> bool {
    let Some(path) = &cx.modules[m].jsx_runtime else {
        return false;
    };
    let runtime = cx.modules.iter().find(|x| x.path == *path);
    runtime.is_some_and(|r| {
        r.ast.items.iter().any(|i| match &i.kind {
            _ if !i.exported => false,
            ast::ItemKind::Function(f) => f.sig.name.name == "jsxWritten",
            ast::ItemKind::Import(i) => i
                .names
                .iter()
                .any(|n| n.alias.as_ref().unwrap_or(&n.name).name == "jsxWritten"),
            _ => false,
        })
    })
}

/// Does `s` return JSX (not from a function inside it)?
fn returns_jsx(s: &ast::Stmt) -> bool {
    use ast::StmtKind as S;
    let block = |b: &ast::Block| b.stmts.iter().any(returns_jsx);
    match &s.kind {
        S::Return(Some(e)) => holds_jsx(e),
        S::Block(b) => block(b),
        S::If { then, els, .. } => block(then) || els.as_ref().is_some_and(|e| returns_jsx(e)),
        S::Switch { cases, .. } => cases.iter().any(|c| c.body.iter().any(returns_jsx)),
        _ => false,
    }
}
