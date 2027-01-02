//! `for (const k in o) body` where `o` may be `null` or `undefined` (a `Record<string, string> |
//! undefined`, #2655). JavaScript lists no keys of a nothing and TypeScript accepts the loop,
//! narrowing `o` in its body. So it is written as
//!
//! ```text
//! if (o != null) { for (const k in o) body }
//! ```
//!
//! with `o` held once in a hidden constant first when it is not a path that reads the same value
//! again (`for (const k in f())`), or one the test doesn't narrow in the loop, which assigns it.
//! An `any` is tested the same way, since it may hold a nothing (#7511), and held unless it is a
//! variable the body leaves alone: `o.meta` is read once, as in JavaScript, and the loop over the
//! constant skips keys its body deletes (`object_keys::for_in_presence_test`).

use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::loop_source::for_in_object;
use super::{FnCx, Want};
use crate::hir::{self, StmtKind as S};

impl FnCx<'_, '_> {
    /// The loop above for `for (kind k in iter) body` (`iter` the parser's `Object.keys(o)`) of
    /// an `o` that may be a nothing; `false` (nothing written) for any other loop.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn for_in_nullable(
        &mut self,
        kind: ast::VarKind,
        pattern: &ast::Pattern,
        iter: &ast::Expr,
        body: &ast::Block,
        label: Option<&ast::Ident>,
        span: velt_common::Span,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let Some(obj) = for_in_object(iter) else {
            return false;
        };
        let Some(t) = self.trial_type(obj) else {
            return false;
        };
        let nullable = self.cx.ty.nothing_of(t).is_some() && self.cx.ty.core(t).is_some();
        let any = !nullable && self.cx.dynamic(t) == Some(crate::any::Dynamic::Any);
        // The loop inside the test, which comes here again.
        if !nullable && (!any || self.for_in_tested.contains_key(&iter.span)) {
            return false;
        }
        // Held once: each key's presence is then tested in the object the loop started on
        // (`for_in_presence_test`), and a getter or a trap that gives the object runs once.
        let held_any = any && self.may_change(obj, body);
        let n = self.f.locals.len();
        let syn = Synth::new(span, n);
        // The parser's loop over `operand`, with its label.
        let of = |operand: ast::Expr| {
            let mut iter = iter.clone();
            if let E::Call { args, .. } = &mut iter.kind {
                args[0] = operand;
            }
            let lp = syn.stmt(ast::StmtKind::ForOf {
                kind,
                pattern: Box::new(pattern.clone()),
                iter: Box::new(iter),
                body: body.clone(),
                is_await: false,
            });
            match label {
                Some(label) => syn.stmt(ast::StmtKind::Labeled {
                    label: label.clone(),
                    body: Box::new(lp),
                }),
                None => lp,
            }
        };
        let null = || syn.expr(E::Lit(ast::Lit::Null));
        let tested = |o: ast::Expr| syn.binary(ast::BinaryOp::NotEq, o, null());
        let read_again = !held_any
            && super::expr::object_keys::reevaluable(obj)
            && (any || self.stays_tested(obj, &tested(obj.clone()), &of(obj.clone())));
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        let operand = match read_again {
            true => obj.clone(),
            false => {
                let held = format!("<forinn#{n}>");
                let h = self.expr(obj, None, Want::Borrow);
                let init = self.share_if_place(h);
                self.hidden_local(syn.ident(&held), init, false, &mut stmts);
                syn.name(&held)
            }
        };
        // `const <text> = typeof o === "string";`, for the test of each key.
        let text = format!("<forint#{n}>");
        let mut inner = vec![];
        if any {
            let kind = syn.expr(E::Unary {
                op: ast::UnaryOp::TypeOf,
                expr: Box::new(operand.clone()),
            });
            let string = syn.expr(E::Lit(ast::Lit::Str("string".to_string())));
            inner.push(syn.stmt(ast::StmtKind::Var(Box::new(ast::VarDecl {
                kind: ast::VarKind::Const,
                pattern: syn.ident_pat(&text),
                ty: None,
                init: Some(syn.binary(ast::BinaryOp::StrictEq, kind, string)),
                span,
                c_const: false,
                c_global: None,
            }))));
            self.for_in_tested.insert(iter.span, text);
        }
        inner.push(of(operand.clone()));
        let test = syn.stmt(ast::StmtKind::If {
            cond: Box::new(tested(operand)),
            then: syn.block(inner),
            els: None,
        });
        self.stmt(&test, &mut stmts);
        if any {
            self.for_in_tested.remove(&iter.span);
        }
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        Self::push(out, S::Block(block), span);
        true
    }

    /// Is `obj` known not to be a nothing in the loop `lp` after `test`? Not a variable the loop
    /// assigns, or one that a closure does, which no test narrows (#5899).
    fn stays_tested(&mut self, obj: &ast::Expr, test: &ast::Expr, lp: &ast::Stmt) -> bool {
        let t = self.trial_with(|lw| {
            lw.push_scope_until(lp.span.hi);
            let (when_true, _) = lw.narrowing(test);
            when_true.iter().for_each(|f| lw.narrow(f));
            lw.unnarrow_loop(lp);
            let t = lw.expr(obj, None, Want::Borrow).ty;
            lw.pop_scope();
            t
        });
        t.is_some_and(|t| self.cx.ty.nothing_of(t).is_none())
    }
}
