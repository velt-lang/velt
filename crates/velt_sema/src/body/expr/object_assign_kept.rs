//! `Object.assign(record, source)` of an object that was given keys its type lacks
//! (`crate::extra_keys`, #8411): object_assign.rs copies the fields its type has one by one, this
//! file all that such an object holds.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `t` an object type whose objects may have keys it lacks (`crate::extra_keys`)?
    pub(super) fn keeps_more(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _) if crate::extra_keys::keeps(self.cx, *d))
            && !self.cx.scopes[self.module].is_std
    }

    /// `if (KeepsKeys(source)) for (const [k, v] of <listed>(source)) target[k] = v; else { <plain> }`:
    /// of an object that keeps keys its type lacks all are copied (#8411). Lowering leaves the test
    /// out where no object of the type keeps one. `symbols`: the copies of its symbol keys, which the
    /// list leaves out.
    pub(super) fn copy_kept(
        &mut self,
        (target, tname): (&hir::Expr, &str),
        sname: &str,
        (plain, symbols): (Vec<hir::Stmt>, Vec<ast::Stmt>),
        span: Span,
    ) -> hir::Stmt {
        let syn = Synth::new(span, span.lo as usize);
        let source = self.expr(&syn.name(sname), None, Want::Borrow);
        let (bool_, unit, str_) = (self.cx.ty.bool_, self.cx.ty.unit, self.cx.ty.str_);
        let value = self.record_args(target.ty).map_or(unit, |(_, v)| v);
        let pair = self.cx.ty.intern(TyKind::Tuple(vec![str_, value]));
        let out = self.cx.ty.array(pair);
        let listed = (self.cx).kept_list_fn((source.ty, out, true), (self.module, span), false);
        let cond = self.intrinsic(Intrinsic::KeepsKeys, vec![source.clone()], bool_, span);
        let call = H::Call {
            callee: hir::Callee::Def(listed, vec![]),
            args: vec![source],
        };
        self.push_scope();
        let mut stmts = vec![];
        let list = self.mk(call, out, span);
        let list_name = format!("{sname}:listed");
        self.named_temp(&list_name, list, &mut stmts);
        let entry = format!("{sname}:entry");
        let index = |object, index| {
            syn.expr(ast::ExprKind::Index {
                object: Box::new(object),
                index: Box::new(index),
                optional: false,
                more: vec![],
            })
        };
        let set = syn.expr(ast::ExprKind::Assign {
            op: None,
            target: Box::new(index(syn.name(tname), index(syn.name(&entry), syn.int(0)))),
            value: Box::new(index(syn.name(&entry), syn.int(1))),
        });
        let each = syn.stmt(ast::StmtKind::ForOf {
            kind: ast::VarKind::Const,
            pattern: Box::new(syn.ident_pat(&entry)),
            iter: Box::new(syn.name(&list_name)),
            body: syn.block(vec![syn.expr_stmt(set)]),
            is_await: false,
        });
        self.stmt(&each, &mut stmts);
        for s in symbols {
            self.stmt(&s, &mut stmts);
        }
        self.pop_scope();
        let mut block = |stmts| {
            let nothing = self.mk(H::Lit(hir::Lit::Unit), unit, span);
            self.with_lets(stmts, nothing)
        };
        let (then, els) = (block(stmts), block(plain));
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        hir::Stmt {
            kind: hir::StmtKind::Expr(self.mk(kind, unit, span)),
            span,
        }
    }
}
