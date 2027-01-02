//! A function expression that uses its own name (`const f = function fact(n: number): number {
//! return n <= 1 ? 1 : n * fact(n - 1); }`): the name is a constant that only the function sees
//! and that holds the function itself. The expression becomes the call of an arrow that declares
//! the function and returns it, `(() => { function fact(n: number): number { ... } return fact;
//! })()`, so a function declared in a body is all the rest of the checker knows. The parser keeps
//! only such expressions, and generators, as `ExprKind::Function` without a `this` type.
//!
//! In `const fact = function fact(...) { ... }` the constant is the same function under the same
//! name, so the name can stay what it finds: the expression becomes the arrow it is without its name,
//! and a generator stays as it is.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, StmtKind as S};

use crate::ast_walk_mut::{walk_expr, walk_item, walk_stmt, MutWalk};
use crate::to_rewrite::Looks;
use crate::SourceModule;

pub(crate) fn rewrite(modules: &[SourceModule], looks: &Looks) -> Option<Vec<SourceModule>> {
    let look = looks.of("look: own_names", modules);
    let done = crate::kept_scans::each("own_names", modules, |i, m| {
        (look[i].own_name)
            .then(|| m.changed(|items| items.iter_mut().for_each(|i| Rewrite.item(i))))
    });
    crate::kept_scans::rewritten(modules, done.iter().map(|d| d.as_ref().as_ref()))
}

struct Rewrite;

impl MutWalk for Rewrite {
    fn item(&mut self, item: &mut ast::Item) {
        match &mut item.kind {
            ast::ItemKind::Var(v) => self.var(v),
            _ => walk_item(self, item),
        }
    }

    fn stmt(&mut self, s: &mut ast::Stmt) {
        match &mut s.kind {
            S::Var(v) => self.var(v),
            _ => walk_stmt(self, s),
        }
    }

    fn expr(&mut self, e: &mut ast::Expr) {
        // The functions inside first: the walk doesn't look into what is put in place of this one.
        walk_expr(self, e);
        let E::Function(f) = &e.kind else { return };
        if f.sig.this_param.is_some() || velt_syntax::scope::own_name_of(f).is_none() {
            return;
        }
        let at = e.span;
        // A placeholder for the moment the function is taken out.
        let E::Function(f) = std::mem::replace(&mut e.kind, E::This) else {
            unreachable!("ICE: a function expression that is none")
        };
        e.kind = declared_and_returned(*f, at);
    }
}

impl Rewrite {
    fn var(&mut self, v: &mut ast::VarDecl) {
        let name = match &v.pattern.kind {
            ast::PatternKind::Ident(id) if v.kind == ast::VarKind::Const => Some(&id.name),
            _ => None,
        };
        if let Some(init) = v.init.as_mut() {
            match &mut init.kind {
                // (With a type written the constant is of that type, which may take less.)
                E::Function(f)
                    if Some(&f.sig.name.name) == name
                        && f.sig.this_param.is_none()
                        && (f.sig.is_generator || v.ty.is_none()) =>
                {
                    self.func(f);
                    if !f.sig.is_generator {
                        let E::Function(f) = std::mem::replace(&mut init.kind, E::This) else {
                            unreachable!("ICE: a function expression that is none")
                        };
                        init.kind = arrow(*f);
                    }
                }
                _ => self.expr(init),
            }
        }
        self.pattern(Some(&mut v.pattern));
    }
}

/// The function expression `f` without its name.
fn arrow(f: ast::FnDecl) -> E {
    let params = (f.sig.params.into_iter())
        .map(|p| ast::ArrowParam {
            name: p.name,
            pattern: p.pattern,
            ty: Some(Box::new(p.ty)),
            default: p.default,
            optional: p.optional,
            rest: p.rest,
        })
        .collect();
    E::Arrow {
        type_params: f.sig.generics.into(),
        params,
        ret: f.sig.ret.map(Box::new),
        throws: f.sig.throws,
        body: ast::ArrowBody::Block(Box::new(f.body.into_block())),
        is_async: f.sig.is_async,
    }
}

/// What is written of the function that [`rewrite`] made an expression declare and return.
pub(crate) struct Made<'a> {
    /// The type of each parameter, and whether it may be left out.
    pub params: Vec<(&'a ast::TypeExpr, bool)>,
    pub rest: bool,
    pub ret: Option<&'a ast::TypeExpr>,
}

/// [`Made`] for `e`, if it is such an expression and its function no generic one: a function value
/// known by its written types, as one a name stands for.
pub(crate) fn made(e: &ast::Expr) -> Option<Made<'_>> {
    let E::Call { callee, .. } = &e.kind else {
        return None;
    };
    let E::Arrow { body, .. } = &callee.kind else {
        return None;
    };
    let ast::ArrowBody::Block(b) = body else {
        return None;
    };
    let ([first, _], true) = (&b.stmts[..], callee.id == ast::NodeId(u32::MAX)) else {
        return None;
    };
    match &first.kind {
        S::Item(item) if item.span == e.span => match &item.kind {
            ast::ItemKind::Function(f) if f.sig.generics.is_empty() => Some(Made {
                params: (f.sig.params.iter())
                    .map(|p| (&p.ty, p.optional || p.default.is_some()))
                    .collect(),
                rest: f.sig.params.last().is_some_and(|p| p.rest),
                ret: f.sig.ret.as_ref(),
            }),
            _ => None,
        },
        // `nested_closures` has made it the constant of an arrow.
        S::Var(v) => match &v.init.as_ref().filter(|i| i.span == e.span)?.kind {
            E::Arrow { params, ret, .. } => Some(Made {
                params: (params.iter())
                    .map(|p| Some((p.ty.as_deref()?, p.optional || p.default.is_some())))
                    .collect::<Option<_>>()?,
                rest: params.last().is_some_and(|p| p.rest),
                ret: ret.as_deref(),
            }),
            _ => None,
        },
        _ => None,
    }
}

/// `(() => { function f(...) { ... } return f; })()` for the function expression `f` at `at`.
fn declared_and_returned(f: ast::FnDecl, at: Span) -> E {
    // Closures are told apart by where they are: the arrow is at the first letters of
    // `function` (or `async`), the function at the whole expression, as it was.
    let head = Span::new(at.file, at.lo, at.lo + 5);
    let expr = |kind: E, span: Span| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    };
    let name = E::Ident(f.sig.name.clone());
    let returned = expr(name, f.sig.name.span);
    let declared = ast::Item {
        kind: ast::ItemKind::Function(f),
        exported: false,
        span: at,
    };
    let stmts = vec![
        ast::Stmt {
            kind: S::Item(declared.into()),
            span: at,
        },
        ast::Stmt {
            kind: S::Return(Some(returned)),
            span: at,
        },
    ];
    let arrow = E::Arrow {
        type_params: vec![].into(),
        params: vec![].into(),
        ret: None,
        throws: None,
        body: ast::ArrowBody::Block(Box::new(ast::Block { stmts, span: at })),
        is_async: false,
    };
    E::Call {
        callee: Box::new(expr(arrow, head)),
        type_args: vec![],
        args: vec![],
        optional: false,
    }
}
