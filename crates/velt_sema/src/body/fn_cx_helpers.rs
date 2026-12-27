//! `FnCx`'s helpers for new expressions, a local's type and kind, a value's use mode, the target of a `break` or `continue`, and
//! what may throw at a point.

use velt_common::{Diagnostic, Span};

use super::{FnCx, LocalKind, Want};
use crate::defs::ThrowSrc;
use crate::hir::{self, LocalId, TyId, UseMode};

impl<'a, 'm> FnCx<'a, 'm> {
    pub fn mk(&self, kind: hir::ExprKind, ty: TyId, span: Span) -> hir::Expr {
        hir::Expr { kind, ty, span }
    }

    /// Error-typed placeholder expression.
    pub fn error_expr(&self, span: Span) -> hir::Expr {
        self.mk(hir::ExprKind::Lit(hir::Lit::Unit), self.cx.ty.error, span)
    }

    pub fn unit_expr(&self, span: Span) -> hir::Expr {
        self.mk(hir::ExprKind::Lit(hir::Lit::Unit), self.cx.ty.unit, span)
    }

    pub fn local_ty(&self, l: LocalId) -> TyId {
        self.f.locals[l.0 as usize].ty
    }

    pub fn local_kind(&self, l: LocalId) -> LocalKind {
        self.f.kinds[l.0 as usize]
    }

    /// Use mode of a value of type `ty` for the given consumer (places written or mutably
    /// borrowed are `BorrowMut` even for Copy types).
    pub fn use_mode(&mut self, ty: TyId, want: Want) -> UseMode {
        if want == Want::BorrowMut {
            UseMode::BorrowMut
        } else if self.cx.is_copy(ty) {
            UseMode::Copy
        } else {
            match want {
                Want::Move => UseMode::Move,
                Want::Borrow => UseMode::Borrow,
                Want::BorrowMut => UseMode::BorrowMut,
            }
        }
    }

    /// The loop / `switch` entry a `break` or `continue` targets (unlabeled: the innermost
    /// entry for `break`, the innermost loop for `continue`).
    pub fn loop_target(
        &mut self,
        label: Option<&velt_syntax::ast::Ident>,
        what: &str,
        span: Span,
    ) -> Option<usize> {
        let is_continue = what == "continue";
        let found = match label {
            None => self
                .f
                .loops
                .iter()
                .rposition(|lp| !(is_continue && lp.is_switch)),
            Some(l) => {
                let found = self
                    .f
                    .loops
                    .iter()
                    .rposition(|lp| lp.label.as_deref() == Some(l.name.as_str()));
                if found.is_none() {
                    self.cx
                        .err(format!("use of undeclared label `{}`", l.name), l.span);
                    return None;
                }
                found
            }
        };
        let Some(i) = found else {
            let msg = if is_continue || self.f.loops.is_empty() {
                format!("`{what}` outside of a loop")
            } else {
                format!("`{what}` outside of a loop or `switch`")
            };
            self.cx.err(msg, span);
            return None;
        };
        if is_continue && self.f.loops[i].is_switch {
            self.cx.err("`continue` cannot target a `switch`", span);
            return None;
        }
        if self.f.finally_loops.is_some_and(|n| i < n) {
            self.cx.error(
                Diagnostic::error(format!("`{what}` cannot leave a `finally` block in a generator"), span)
                    .with_note("TypeScript allows this; Velt doesn't because the `finally` block also runs when the generator is closed early (`return()`, or dropping it), where the generator must finish; write the loop inside the `finally` block, or move the `finally` code out of the loop"),
            );
            return None;
        }
        Some(i)
    }

    /// Record something that may throw at this point (caught by the innermost `try`, else
    /// propagated by the function). What isn't a call says so by its place
    /// (`hir::Program::throwing_ops`): the checked body may not show it.
    pub fn throw_src(&mut self, s: ThrowSrc) {
        if let ThrowSrc::Direct(_, at) = s {
            self.cx.throwing_ops.insert(at);
        }
        self.throw_src_shown(s);
    }

    /// A call at `span` of a function value whose type says it throws `t`: the body shows the
    /// call and the type, by which it is found out whether it does.
    pub fn throw_by_value(&mut self, t: TyId, span: Span) {
        self.throw_src_shown(ThrowSrc::Direct(t, span));
    }

    /// What a `try` took down and doesn't catch: it leaves for the next one out. Each was recorded
    /// where it is met, so a call of a function value stays one whose type answers for it.
    pub fn pass_on(&mut self, srcs: Vec<ThrowSrc>) {
        srcs.into_iter().for_each(|s| self.throw_src_shown(s));
    }

    fn throw_src_shown(&mut self, s: ThrowSrc) {
        if self.any_calls_only_in(&s) {
            self.note_any_off();
            return;
        }
        if self.of_own_collection(&s) {
            return;
        }
        match self.f.tries.last_mut() {
            Some(t) => t.push(s),
            None => self.f.uncaught.push(s),
        }
    }

    /// A call by std of a method of a `Map` or `Set` it made itself: none of the overrides a program's
    /// subclass gives the method runs there, so what they throw isn't thrown.
    fn of_own_collection(&self, s: &ThrowSrc) -> bool {
        let ThrowSrc::Call(d, targs, _) = s else {
            return false;
        };
        if !self.cx.scopes[self.module].is_std {
            return false;
        }
        let concrete = !targs.iter().any(|&t| self.cx.ty.mentions_param(t));
        velt_common::own_collections::calls_own_collection(
            self.cx.modules[self.module].path.as_str(),
            &self.cx.fn_info(*d).name,
            concrete,
        )
    }
}
