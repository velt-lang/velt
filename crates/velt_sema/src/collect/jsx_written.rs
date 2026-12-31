//! The second body of a component whose JSX can be written straight to the output of its runtime
//! (`body/expr/jsx/write.rs`): `function Row(props) { return <li/>; }` is also declared as `Row (JSX
//! out)(props, <out>): void`, under a name no source can spell, when the runtime exports
//! `jsxWritten`. Its `return <li/>;` writes. Only a call from other written JSX reaches it.

use velt_common::Span;
use velt_syntax::ast;

use super::ItemDefs;
use crate::body::expr::jsx::holds_jsx;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// The output's parameter where the source names none.
pub(crate) const OUT_PARAM: &str = "(JSX out)";

/// The props of a component made by a call.
const PROPS_PARAM: &str = "(JSX props)";

/// The name component `name`'s writing body is bound under.
pub(crate) fn written_name(name: &str) -> String {
    format!("{name} (JSX out)")
}

/// Declares the writing body of `item` of module `m`, if it is such a component.
pub(super) fn declare<'m>(cx: &mut Ctx<'m>, m: usize, item: &'m ast::Item, items: &mut ItemDefs) {
    let Some(f) = second(cx, m, item) else {
        return;
    };
    let item = Box::leak(Box::new(ast::Item {
        kind: ast::ItemKind::Function(f),
        exported: false,
        span: item.span,
    }));
    super::declare::declare_item(cx, m, item, items);
}

/// The writing body of component `item`, edited, and the definition it is the code of
/// (`crate::kept`).
pub(crate) fn again(cx: &Ctx, m: usize, item: &ast::Item) -> Option<(DefId, &'static ast::FnDecl)> {
    let f = second(cx, m, item)?;
    let crate::ctx::Item::Def(d) = cx.scopes[m].items.get(&f.sig.name.name)? else {
        return None;
    };
    Some((*d, Box::leak(Box::new(f))))
}

/// The writing body of `item` of module `m`, if it is such a component.
fn second(cx: &Ctx, m: usize, item: &ast::Item) -> Option<ast::FnDecl> {
    if let ast::ItemKind::Var(v) = &item.kind {
        return made_component(cx, m, v);
    }
    let ast::ItemKind::Function(f) = &item.kind else {
        return None;
    };
    let s = &f.sig;
    let plain = !s.is_async && !s.is_generator && !s.is_unsafe && f.overloads.is_empty();
    let made = s.params.last().is_some_and(|p| p.name.name == OUT_PARAM);
    if !plain || made || s.params.len() > 1 || !s.name.name.starts_with(char::is_uppercase) {
        return None;
    }
    if !writes(cx, m) || !f.body.stmts.iter().any(returns_jsx) {
        return None;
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
    Some(f)
}

/// `const Row = component<P>((props, cx) => …)`, `component` imported from the module's JSX import
/// source whose runtime exports `jsxWriteComponent`: `function "Row (JSX out)"(props: P, <out>) {
/// JSX.jsxWriteComponent(<the arrow>, props, <out>); }`. The constant itself isn't read, so the
/// function reaches no module state.
fn made_component(cx: &Ctx, m: usize, v: &ast::VarDecl) -> Option<ast::FnDecl> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    let ast::ExprKind::Call {
        callee,
        type_args,
        args,
        optional: false,
    } = &v.init.as_ref()?.kind
    else {
        return None;
    };
    let (ast::ExprKind::Ident(made_by), [setup]) = (&callee.kind, args.as_slice()) else {
        return None;
    };
    let ast::ExprKind::Arrow { params, .. } = &setup.kind else {
        return None;
    };
    if v.kind != ast::VarKind::Const
        || !name.name.starts_with(char::is_uppercase)
        || !exports(cx, m, "jsxWriteComponent")
        || !from_source(cx, m, &made_by.name)
    {
        return None;
    }
    let at = Span::new(name.span.file, name.span.lo, name.span.lo);
    let id = |name: &str| ast::Ident {
        name: name.to_string(),
        span: at,
    };
    let ty = |kind| ast::TypeExpr { kind, span: at };
    let props = match type_args.as_slice() {
        [p] => p.clone(),
        [] => match params.first().and_then(|p| p.ty.as_ref()) {
            Some(t) => (**t).clone(),
            None => ty(ast::TypeExprKind::Object(vec![])),
        },
        _ => return None,
    };
    let expr = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span: at,
    };
    let read = |name: &str| expr(ast::ExprKind::Ident(id(name)));
    let call = ast::ExprKind::Call {
        callee: Box::new(expr(ast::ExprKind::Member {
            object: Box::new(read("JSX")),
            prop: id("jsxWriteComponent"),
            optional: false,
        })),
        type_args: vec![],
        args: vec![setup.clone(), read(PROPS_PARAM), read(OUT_PARAM)],
        optional: false,
    };
    let param = |name: &str, ty| ast::Param {
        name: id(name),
        pattern: None,
        ty,
        default: None,
        decorators: vec![],
        optional: false,
        rest: false,
        span: at,
    };
    let named = |path| ty(ast::TypeExprKind::Named { path, args: vec![] });
    let sig = ast::FnSig {
        name: ast::Ident {
            name: written_name(&name.name),
            span: name.span,
        },
        generics: vec![],
        params: vec![
            param(PROPS_PARAM, props),
            param(OUT_PARAM, named(vec![id("JSX"), id("Out")])),
        ],
        ret: Some(named(vec![id("void")])),
        throws: None,
        is_async: false,
        is_unsafe: false,
        is_decorator: false,
        decorators: vec![],
        generator: None,
        host: None,
        c: None,
        is_generator: false,
        this_param: None,
        span: at,
    };
    let body = ast::Block {
        stmts: vec![ast::Stmt {
            kind: ast::StmtKind::Expr(expr(call)),
            span: at,
        }],
        span: v.span,
    };
    Some(ast::FnDecl {
        sig,
        body: body.into(),
        overloads: vec![],
    })
}

/// Is `name` imported from the JSX import source of module `m`?
fn from_source(cx: &Ctx, m: usize, name: &str) -> bool {
    let module = &cx.modules[m];
    let source = (module.jsx_runtime.as_deref()).and_then(|r| r.strip_suffix("/jsx-runtime"));
    module.ast.items.iter().any(|i| match &i.kind {
        ast::ItemKind::Import(i) => {
            // The runtime's package: `ui` resolves to `…/ui/src/lib` beside `…/ui/src/jsx-runtime`.
            let named = |n: &ast::ImportName| n.alias.as_ref().unwrap_or(&n.name).name == name;
            i.names.iter().any(named)
                && source.is_some_and(|s| s == i.from || s.starts_with(&format!("{}/", i.from)))
        }
        _ => false,
    })
}

/// Does the JSX runtime of module `m` export `jsxWritten`?
fn writes(cx: &Ctx, m: usize) -> bool {
    exports(cx, m, "jsxWritten")
}

/// Does the JSX runtime of module `m` export function `name`?
fn exports(cx: &Ctx, m: usize, name: &str) -> bool {
    let Some(path) = &cx.modules[m].jsx_runtime else {
        return false;
    };
    let runtime = cx.modules.iter().find(|x| x.path == *path);
    runtime.is_some_and(|r| {
        r.ast.items.iter().any(|i| match &i.kind {
            _ if !i.exported => false,
            ast::ItemKind::Function(f) => f.sig.name.name == name,
            ast::ItemKind::Import(i) => i
                .names
                .iter()
                .any(|n| n.alias.as_ref().unwrap_or(&n.name).name == name),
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
