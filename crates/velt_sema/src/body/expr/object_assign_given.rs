//! `Object.assign(target, source)` of a source that may have been given keys its type lacks, by a write
//! through an `any` or through a view (`crate::extra_keys`): object_assign.rs copies the fields its type
//! has one by one, this file the other keys, as writes through an `any` of the target. Asked for only
//! in the round after the one that found that the program gives such an object keys
//! (`Ctx::assigns_given`), so any other program is checked and compiled as without it.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, TyId};

impl FnCx<'_, '_> {
    /// Can an object of type `t` keep a key its type lacks?
    fn may_keep_given(&self, t: TyId) -> bool {
        self.keeps_more(t)
            || (self.cx.class_of(t)).is_some_and(|(d, _)| {
                crate::extra_keys::class_keeps(self.cx, d) && !self.cx.declared_by_std(t)
            })
    }

    /// May one of type `t`, a source, have such a key?
    fn may_have_given(&mut self, t: TyId) -> bool {
        self.may_keep_given(t) && self.cx.assigns_given(t)
    }

    /// `if (KeepsKeys(source)) for (const k of Object.keys(source as any)) if (k !== "<name>" && …) (target as any)[k] =
    /// (source as any)[k];` into `lets`, with the `names` the source's type has, which are copied
    /// already. Nothing where the source has no other keys, or the target keeps none.
    pub(super) fn copy_given(
        &mut self,
        (target, to): (&ast::Expr, TyId),
        (source, from, at): (&str, TyId, Span),
        names: &[String],
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) {
        let record = self.record_args(to).is_some();
        if !record && !self.may_keep_given(to) || !self.may_have_given(from) {
            return;
        }
        let syn = Synth::new(span, span.lo as usize);
        // (A write through an `any` made on the spot names its object by where the cast is.)
        let any = |e: ast::Expr, at: Span| ast::Expr {
            span: at,
            ..syn.expr(ast::ExprKind::Cast {
                expr: Box::new(e),
                ty: Box::new(syn.named_type("any")),
            })
        };
        let index = |object, key| {
            syn.expr(ast::ExprKind::Index {
                object: Box::new(object),
                index: Box::new(key),
                optional: false,
                more: vec![],
            })
        };
        let key = format!("{source}:key");
        let set = syn.expr_stmt(syn.expr(ast::ExprKind::Assign {
            op: None,
            target: Box::new(match record {
                true => index(target.clone(), syn.name(&key)),
                false => index(any(target.clone(), target.span), syn.name(&key)),
            }),
            value: Box::new(index(any(syn.name(source), at), syn.name(&key))),
        }));
        let other = |n: &String| {
            let name = syn.expr(ast::ExprKind::Lit(ast::Lit::Str(n.clone())));
            syn.binary(ast::BinaryOp::StrictNotEq, syn.name(&key), name)
        };
        let test = (names.iter().map(other)).reduce(|a, b| syn.binary(ast::BinaryOp::And, a, b));
        let body = match test {
            Some(cond) => syn.stmt(ast::StmtKind::If {
                cond: Box::new(cond),
                then: syn.block(vec![set]),
                els: None,
            }),
            None => set,
        };
        let listed = syn.method(syn.name("Object"), "keys", vec![any(syn.name(source), at)]);
        let each = syn.stmt(ast::StmtKind::ForOf {
            kind: ast::VarKind::Const,
            pattern: Box::new(syn.ident_pat(&key)),
            iter: Box::new(listed),
            body: syn.block(vec![body]),
            is_await: false,
        });
        // Asked of the object first: most of such a type have no such key.
        let (bool_, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
        let object = self.expr(&syn.name(source), None, Want::Borrow);
        let cond = self.intrinsic(Intrinsic::KeepsKeys, vec![object], bool_, span);
        let mut stmts = vec![];
        self.push_scope();
        self.stmt(&each, &mut stmts);
        self.pop_scope();
        let nothing = self.mk(H::Lit(hir::Lit::Unit), unit, span);
        let then = self.with_lets(stmts, nothing);
        let els = self.mk(H::Lit(hir::Lit::Unit), unit, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        lets.push(hir::Stmt {
            kind: hir::StmtKind::Expr(self.mk(kind, unit, span)),
            span,
        });
    }
}
