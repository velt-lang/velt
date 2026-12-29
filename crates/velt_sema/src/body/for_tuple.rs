//! `for (const x of t)` over a tuple: a loop over its indices, `const x = t[i]`, so that nothing
//! is made for it and a write to `t` during the loop shows, as in JavaScript.

use velt_syntax::ast::{self, BinaryOp, ExprKind as E, StmtKind as T};

use super::consume::Synth;
use super::for_iter::ForOfParts;
use super::{FnCx, LocalKind};
use crate::hir::{self, StmtKind as S, TyKind};

impl FnCx<'_, '_> {
    /// The loop over the tuple `it`.
    pub(super) fn for_of_tuple(
        &mut self,
        it: hir::Expr,
        p: ForOfParts<'_>,
        out: &mut Vec<hir::Stmt>,
    ) {
        let n = match self.cx.ty.kind(it.ty) {
            TyKind::Tuple(ts) => ts.len(),
            _ => unreachable!("ICE: a loop over a tuple that is none"),
        };
        let syn = Synth::new(p.span, self.f.locals.len());
        let shared = self.share_if_place(it);
        self.push_scope_until(p.span.hi);
        let tuple = self.declare_local(&syn.ident(&syn.array), shared.ty, LocalKind::Const);
        let mut stmts = vec![];
        let bind = S::Let {
            local: tuple,
            init: Some(shared),
        };
        Self::push(&mut stmts, bind, p.span);
        let var = |kind, pattern: ast::Pattern, init: ast::Expr| {
            let span = pattern.span;
            let decl = T::Var(Box::new(ast::VarDecl {
                kind,
                pattern,
                ty: None,
                init: Some(init),
                span,
                c_const: false,
                c_global: None,
            }));
            ast::Stmt { kind: decl, span }
        };
        let index = || syn.name(&syn.index);
        let element = syn.expr(E::Index {
            object: Box::new(syn.name(&syn.array)),
            index: Box::new(index()),
            optional: false,
            more: vec![],
        });
        let body = ast::Stmt {
            kind: T::Block(p.body.clone()),
            span: p.body.span,
        };
        let next = syn.expr(E::Assign {
            op: Some(BinaryOp::Add),
            target: Box::new(index()),
            value: Box::new(syn.int(1)),
        });
        let init = var(ast::VarKind::Let, syn.ident_pat(&syn.index), syn.int(0));
        let each = ast::Stmt {
            kind: T::For {
                init: Some(Box::new(init)),
                cond: Some(Box::new(syn.binary(BinaryOp::Lt, index(), syn.int(n)))),
                update: Some(Box::new(next)),
                body: syn.block(vec![var(p.kind, p.pattern.clone(), element), body]),
            },
            span: p.span,
        };
        let T::For {
            init,
            cond,
            update,
            body,
        } = &each.kind
        else {
            unreachable!("ICE: a `for` made above");
        };
        let (init, cond, update) = (init.as_deref(), cond.as_deref(), update.as_deref());
        self.for_loop(init, cond, update, body, p.label, &each, &mut stmts);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span: p.span,
        };
        Self::push(out, S::Block(block), p.span);
    }
}
