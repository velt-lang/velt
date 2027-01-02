//! `v.join(sep)` of an `any` `v` (#1462): an array held is joined as `Array.prototype.join` does, by the
//! hooks `anyJoinMethod` and `anyJoinNone`; of any other value, and of a proxy, it is the call of its own `join` that a
//! call through `any` is, with that call's errors (`v.join is not a function`).

use velt_common::Span;
use velt_syntax::ast;

use super::text_site_arg;
use crate::body::FnCx;
use crate::body::Want;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The call as it is written: its callee, as a `TypeError` names it, and where.
struct Join<'a> {
    prop: &'a ast::Ident,
    text: String,
    any: TyId,
    span: Span,
}

impl FnCx<'_, '_> {
    /// Is `v.prop(args)` such a call?
    pub(in crate::body) fn is_any_join(&self, prop: &ast::Ident, args: &[ast::Expr]) -> bool {
        prop.name == "join" && args.len() <= 1 && !self.cx.scopes[self.module].is_std
    }

    /// The call (module docs) on `recv`, which is an `any`.
    pub(in crate::body) fn join_of_any(
        &mut self,
        recv: hir::Expr,
        any: TyId,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        self.note_dyn_members();
        let text = format!("{}.{}", self.callee_text(&recv), prop.name);
        let join = Join {
            prop,
            text,
            any,
            span,
        };
        let recv = self.share_if_place(recv);
        self.with_temp("<list>", recv, span, span, |lw, v| {
            let Some(sep) = args.first() else {
                return lw.joins_any(&join, v, None);
            };
            let sep = lw.expr(sep, Some(any), Want::Move);
            let sep = lw.share_if_place(sep);
            let sep = lw.coerce(sep, any);
            lw.with_temp("<sep>", sep, span, span, |lw, sep| {
                lw.joins_any(&join, v, Some(sep))
            })
        })
    }

    /// [`Self::any_join`] of the variable `v` with the one in `sep`; `None`: none is written, which is not
    /// `undefined` to another value's own `join` (#3812).
    fn joins_any(&mut self, join: &Join, v: &ast::Expr, sep: Option<&ast::Expr>) -> hir::Expr {
        let (any, span) = (join.any, join.span);
        let (read, bool_) = (self.expr(v, None, Want::Borrow), self.cx.ty.bool_);
        // (Not a proxy of one, whose traps see what the call of its `join` reads.)
        let list = self.intrinsic(Intrinsic::AnyIsArray, vec![read], bool_, span);
        let (of, site) = (ty::Any::of(v.clone()), text_site_arg(span));
        let joined = match sep {
            Some(sep) => {
                let call = hooks::any_join_method(of, ty::Any::of(sep.clone()), site);
                self.text_helper_call(call, span)
            }
            None => self.text_helper_call(hooks::any_join_none(of, site), span),
        };
        let names = &mut self.cx.method_facts.call_names;
        names.insert(join.prop.name.clone());
        let key = self.key_lit(&join.prop.name, join.prop.span);
        let text = self.key_lit(&join.text, span);
        let mut all = vec![self.expr(v, None, Want::Borrow), key, text];
        all.extend(sep.map(|s| self.expr(s, Some(any), Want::Move)));
        self.note_any_call();
        // A list is joined nearly always: no clause has to name what an object's own `join` throws.
        self.cx.hidden_throws.insert(span);
        let called = self.any_call_op(Intrinsic::AnyCall, all, any, span);
        let kind = H::If {
            cond: Box::new(list),
            then: Box::new(joined),
            els: Box::new(called),
        };
        self.mk(kind, any, span)
    }
}
