//! Reads of a group of std's `RegExpMatch` that JavaScript's match array gives as `undefined`
//! when the group did not take part (#3562): its typed `m[n]` is a `string` (`""` there), so the
//! forms that observe the difference test it instead. `m[n] === undefined`, `== null` and
//! `?? d` are `never_null.rs`'s element test; `m?.[n]`, and `m[n]` in a text or printed, are
//! here.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// std's match class.
const REGEXP_MATCH: &str = velt_common::std_item!(text_regex_regexp_match, "RegExpMatch");

impl FnCx<'_, '_> {
    /// Is `t` std's `RegExpMatch`, or a type parameter bounded by it (`T extends RegExpMatch`)?
    pub(in crate::body) fn is_regexp_match(&mut self, t: TyId) -> bool {
        let t = self.class_bound(t).unwrap_or(t);
        self.is_std_class(t, REGEXP_MATCH)
    }

    /// `m?.[n]` on a match `v` (the chain's present value) with `n` a whole number literal:
    /// `v.at(n)`, `undefined` for a group that did not take part or does not exist, as in
    /// JavaScript. (A computed `n` reads `v[n]`: `at` counts a negative one from the end.)
    pub(super) fn match_group_read(
        &mut self,
        v: &hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Lit(ast::Lit::Int { .. }) = &index.kind else {
            return None;
        };
        if want == Want::BorrowMut || !self.is_regexp_match(v.ty) {
            return None;
        }
        let at = ast::Ident {
            name: "at".into(),
            span,
        };
        let recv = self.as_class_bound(v.clone());
        Some(self.method_call_on(recv, &at, &[], std::slice::from_ref(index), None, span))
    }

    /// Is `h` the checked read `m[n]` of a match, in the program's own code, of a group that may be
    /// missing?
    pub(super) fn is_group_read(&self, h: &hir::Expr) -> bool {
        self.is_any_group_read(h) && self.may_be_missing_group(h)
    }

    /// The same of a group that may be missing or not.
    pub(super) fn is_any_group_read(&self, h: &hir::Expr) -> bool {
        let hir::ExprKind::Call {
            callee: hir::Callee::Def(read, _),
            args,
        } = &h.kind
        else {
            return false;
        };
        args.first()
            .is_some_and(|a| self.is_std_class(a.ty, REGEXP_MATCH))
            && self
                .cx
                .fn_info(*read)
                .name
                .ends_with(velt_syntax::operators::INDEX)
            && !self.cx.modules[self.module].is_std
    }

    /// The checked read `h`, where it is `m[n]` of a match, through std's `method` of the match,
    /// which gives a group that did not take part as `undefined` (`"undefined"` in a text), where
    /// `m[n]` gives `""`: a group that matched nothing is a real `""`, so the value can't tell.
    /// `Err(h)` for anything else, and in std, which reads `m[n]` as it is. (A variable that holds
    /// an `m[n]` holds its `""`.)
    pub(super) fn match_group_as(
        &mut self,
        mut h: hir::Expr,
        method: &str,
    ) -> Result<hir::Expr, hir::Expr> {
        // A computed `n`, evaluated once before the read.
        if let hir::ExprKind::Block(hir::Block { value: Some(v), .. }) = &mut h.kind {
            let taken = std::mem::replace(&mut **v, self.error_expr(h.span));
            let (read, text) = match self.match_group_as(taken, method) {
                Ok(read) => (read, true),
                Err(read) => (read, false),
            };
            let ty = read.ty;
            **v = read;
            if text {
                h.ty = ty;
                return Ok(h);
            }
            return Err(h);
        }
        let hir::ExprKind::Call {
            callee: hir::Callee::Def(read, _),
            args,
        } = &mut h.kind
        else {
            return Err(h);
        };
        let read = *read;
        let Some(recv) = args.first().map(|a| a.ty) else {
            return Err(h);
        };
        if self.cx.modules[self.module].is_std
            || !self.is_std_class(recv, REGEXP_MATCH)
            || self.class_method(recv, velt_syntax::operators::INDEX) != Some(read)
        {
            return Err(h);
        }
        let Some(to) = self.class_method(recv, method) else {
            return Err(h);
        };
        let ret = self.cx.fn_info(to).ret;
        if let hir::ExprKind::Call { callee, .. } = &mut h.kind {
            *callee = hir::Callee::Def(to, vec![]);
        }
        h.ty = ret;
        Ok(h)
    }
}
