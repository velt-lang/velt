//! Parameters declared `never` (`function assertNever(x: never)`, #5414). For the types no call
//! passes one, so the compiled call has no place for it. A call through `any` or a cast to another
//! function type passes one all the same, which JavaScript's function sees: it runs exactly when
//! data doesn't match its type, and says what it got. So such a call keeps the value
//! (std/lang/hooks/never_args.velt), and the body starts by taking it:
//!
//! ```text
//! function f(x: never) { … }   →   function f(x: never) { const x: any = neverArg(); … }
//! ```
//!
//! Callers still see a `never` parameter. In the body the `any` is a `never` where the two differ
//! for the types: a member of it is an error ([`FnCx::never_member`]), and it is an argument for
//! another `never` parameter ([`FnCx::pass_never_param`]).

use velt_common::Span;
use velt_syntax::ast;

use super::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, LocalId, StmtKind as S, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// The start of a body whose parameters are `params` (each one's name, written type and type),
    /// appended to `out`.
    pub(crate) fn never_prologue<'p>(
        &mut self,
        params: impl IntoIterator<Item = (&'p ast::Ident, Option<&'p ast::TypeExpr>, TyId)>,
        out: &mut Vec<hir::Stmt>,
    ) {
        for (name, written, ty) in params {
            if ty != self.cx.ty.never || written.is_none() || self.cx.scopes[self.module].is_std {
                continue;
            }
            let Some(any) = self.any_ty() else { return };
            let module = velt_common::std_module!(lang_hooks_never_args);
            self.cx.demand_std(module);
            let init = hooks::never_arg().emit(self, any, name.span);
            // In place of the parameter, whose name a `let` of the body still can't take.
            let local = self.new_local(&name.name, any, false, name.span, LocalKind::Const);
            if let Some(scope) = self.f.scopes.last_mut() {
                scope.names.insert(name.name.clone(), local);
            }
            self.rec_local_decl(local);
            self.f.never_params.insert(local);
            out.push(hir::Stmt {
                kind: S::Let {
                    local,
                    init: Some(init),
                },
                span: name.span,
            });
        }
    }

    /// Is local `l` (of this frame, or the variable it captures) a parameter declared `never`?
    fn is_never_local(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return f.never_params.contains(&l),
            }
        }
        false
    }

    /// Is `e` a parameter declared `never`?
    pub(crate) fn is_never_param(&mut self, e: &ast::Expr) -> bool {
        let none = |f: &super::frame::Frame| f.never_params.is_empty();
        if none(&self.f) && self.outer.iter().all(none) {
            return false;
        }
        let ast::ExprKind::Ident(id) = &super::expr::assign_paths::strip_parens(e).kind else {
            return false;
        };
        self.lookup_local(&id.name, id.span)
            .is_some_and(|l| self.is_never_local(l))
    }

    /// Is `h` the read of a parameter declared `never`?
    pub(crate) fn holds_never_param(&self, h: &hir::Expr) -> bool {
        matches!(&h.kind, H::Local(l, _) if self.is_never_local(*l))
    }

    /// The type of the variable `v`, annotated `ann`, and whether it is one more name of a parameter
    /// declared `never` (`const _exhaustive: never = x`), whose value it holds.
    pub(crate) fn never_param_copy(
        &mut self,
        v: &ast::VarDecl,
        ann: Option<TyId>,
    ) -> (Option<TyId>, bool) {
        let copy = ann == Some(self.cx.ty.never)
            && v.init.as_ref().is_some_and(|e| self.is_never_param(e));
        (if copy { self.any_ty() } else { ann }, copy)
    }

    /// The error for a member `name` of a parameter declared `never` (TypeScript's TS2339).
    pub(crate) fn never_member(&mut self, name: &str, span: Span) -> hir::Expr {
        self.cx
            .err(format!("no field `{name}` on type `never`"), span);
        self.error_expr(span)
    }

    /// The value `h` of a parameter declared `never` where a `never` is expected: an argument for
    /// another such parameter is kept for the function called; anywhere else it is a `TypeError`
    /// when the program gets there, as no `never` holds it. `Err(h)` for any other value.
    pub(crate) fn pass_never_param(&mut self, h: hir::Expr) -> Result<hir::Expr, hir::Expr> {
        let (true, Some(any)) = (self.holds_never_param(&h), self.any_ty()) else {
            return Err(h);
        };
        let span = h.span;
        if !self.f.in_call {
            let never = self.cx.ty.never;
            self.note_cast_fault();
            return Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![h], never, span));
        }
        let first = !std::mem::replace(&mut self.f.passed_never, true);
        let h = self.share_if_place(h);
        let h = self.coerce(h, any);
        let first = self.bool_lit_at(first, span);
        let unit = self.cx.ty.unit;
        Ok(hooks::never_pass(ty::Any::of(h), ty::Bool::of(first)).emit(self, unit, span))
    }
}
