//! `Object.assign(target, source)` of a source that may have been given keys its type lacks, by a write
//! through an `any` or through a view (`crate::extra_keys`): object_assign.rs copies the fields its type
//! has one by one, this file the other keys, as writes through an `any` of the target. Asked for only
//! in the round after the one that found that the program gives such an object keys
//! (`Ctx::assigns_given`), so any other program is checked and compiled as without it.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::consume::Synth;
use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// `for (const k of Object.keys(source as any)) if (k !== "<name>" && …) (target as any)[k] =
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
        let keeps = |s: &Self, t: TyId| {
            s.keeps_more(t)
                || (s.cx.class_of(t)).is_some_and(|(d, _)| {
                    crate::extra_keys::class_keeps(s.cx, d) && !s.cx.declared_by_std(t)
                })
        };
        if !keeps(self, from) || !record && !keeps(self, to) || !self.cx.assigns_given(from) {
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
        self.stmt(&each, lets);
    }
}
