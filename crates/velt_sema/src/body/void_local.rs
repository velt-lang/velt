//! A variable without a type annotation that holds the result of a call giving nothing
//! (`const r = log("x")`, `const r = await note("x")`): as in TypeScript, it holds `undefined`
//! (#4400). The variable's type is `undefined`, and its initializer runs, then gives
//! `undefined`. A variable written `: void` stays an error (#1428). The array
//! methods that change the array in place return it (#3760), so `const sorted = xs.sort()`
//! holds the array.

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::pattern::BindCtx;
use super::{FnCx, Want};
use crate::defs::DefInfo;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `r = log("y")` into a place of type `undefined` (a variable holding a `void` result, one
    /// `undefined` by inference, also from a closure): the value run, then `undefined`. Any
    /// other store as it is. TypeScript refuses it for a variable written `: undefined`; the
    /// value is `undefined` there too.
    pub(crate) fn void_store(&mut self, place: &hir::Expr, v: hir::Expr) -> hir::Expr {
        let undefined = self.cx.ty.undefined();
        match v.ty == self.cx.ty.unit && place.ty == undefined {
            true => self.void_as_undefined(v),
            false => v,
        }
    }

    /// `h`, the body of an arrow without a result type: the `undefined` of a `void` read
    /// ([`Self::void_read`]) is that `void` again, so `(a) => a.input` gives nothing, as
    /// `() => log("x")` does.
    pub(super) fn void_read_result(&mut self, h: hir::Expr) -> hir::Expr {
        use hir::ExprKind as H;
        if h.ty != self.cx.ty.undefined() {
            return h;
        }
        match h.kind {
            H::Block(mut b)
                if b.stmts.len() == 1
                    && matches!(b.value.as_deref(), Some(v) if matches!(v.kind, H::Lit(hir::Lit::Null))) =>
            {
                b.value = None;
                self.mk(H::Block(b), self.cx.ty.unit, h.span)
            }
            kind => hir::Expr { kind, ..h },
        }
    }

    /// The initializer `h` (of `e`) of a module-level variable without a type: as a local's
    /// (`stmt.rs`), a `void` result is `undefined`.
    pub(crate) fn void_global(&mut self, h: hir::Expr) -> hir::Expr {
        match h.ty == self.cx.ty.unit {
            true => self.void_as_undefined(h),
            false => h,
        }
    }

    /// `return r` with `r` an `undefined` (a variable holding a `void` result) from a function
    /// giving nothing (`ret` is `void`): `r` run, then the function returns, as TypeScript
    /// allows. `None` for any other `return`.
    pub(crate) fn undefined_returned(&mut self, e: &ast::Expr, ret: TyId) -> Option<hir::Expr> {
        let undefined = self.cx.ty.undefined();
        if ret != self.cx.ty.unit
            || self.trial_type(e) != Some(undefined) && !self.is_awaited_nothing(e)
        {
            return None;
        }
        let h = self.expr(e, None, Want::Move);
        Some(self.undefined_as_void(h))
    }

    /// `h`, an `undefined`, where a `void` is expected (`send(r)` with `send: (x: void) => ..`):
    /// `h` run, which leaves nothing to keep.
    pub(crate) fn undefined_as_void(&mut self, h: hir::Expr) -> hir::Expr {
        let span = h.span;
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Expr(h),
            span,
        };
        let block = hir::Block {
            stmts: vec![stmt],
            value: None,
            span,
        };
        self.mk(hir::ExprKind::Block(block), self.cx.ty.unit, span)
    }

    /// `h`, a value read where `exp` is expected: a parameter, field or element of type `void`
    /// (`args.input` of a `HandlerArgs<void>`) is the `undefined` it holds (#930), and so is the
    /// result of a function declared to return a `T` that is `void` here (`box.get()`). Any other
    /// call that gives nothing stays one: its uses are reported or handled where they are.
    pub(super) fn void_read(&mut self, h: hir::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        use hir::ExprKind as H;
        let unit = self.cx.ty.unit;
        // `void | null` takes the `void` itself.
        let wanted = exp.is_some_and(|t| t == unit || self.cx.ty.opt_payload(t) == Some(unit));
        if h.ty != unit || wanted || want == Want::BorrowMut {
            return h;
        }
        let read = match &h.kind {
            H::Local(..) | H::Field { .. } | H::Index { .. } => true,
            H::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => matches!(&self.cx.info[d.0 as usize],
                DefInfo::Fn(f) if matches!(self.cx.ty.kind(f.ret), TyKind::Param(_))),
            _ => false,
        };
        if !read {
            return h;
        }
        // `xs[5]` past the end of a `void[]` is `undefined` too: no element is read.
        let h = match h.kind {
            H::Index { base, index, .. } => {
                let stmts = [base, index].map(|e| hir::Stmt {
                    span: e.span,
                    kind: hir::StmtKind::Expr(*e),
                });
                let block = hir::Block {
                    stmts: stmts.into(),
                    value: None,
                    span: h.span,
                };
                self.mk(H::Block(block), unit, h.span)
            }
            kind => hir::Expr { kind, ..h },
        };
        self.void_as_undefined(h)
    }

    /// Is `obj` always `null` or `undefined` (`undefined` alone: a variable holding a `void`
    /// result)? Reported for a read of `prop` (`r.length`), or of a `?.` chain, which reads
    /// nothing from it: TypeScript refuses both (TS2339 on `never`).
    pub(crate) fn always_nothing(&mut self, obj: &hir::Expr, prop: Option<&str>) -> bool {
        if self.cx.ty.opt_payload(obj.ty) != Some(self.cx.ty.never) {
            return false;
        }
        let what = self.cx.ty.nothing_of(obj.ty).map_or("null", |n| n.word());
        let msg = match prop {
            Some(p) => format!("cannot read `{p}`: the value is always `{what}`"),
            None => format!("`?.` on a value that is always `{what}` reads nothing"),
        };
        self.cx
            .error(with_void_note(Diagnostic::error(msg, obj.span), what));
        true
    }

    /// `const [y] = r` / `const { z } = r` (an array or object pattern, `p`) with `r` always
    /// `null` or `undefined`: reported, its bindings declared without a type so nothing else is
    /// reported for them. A name bound to such a value (`for (const x of xs)` with `xs:
    /// undefined[]`) reads nothing from it and is not one.
    pub(crate) fn nothing_pattern(
        &mut self,
        p: &ast::Pattern,
        ty: TyId,
        ctx: BindCtx,
    ) -> Option<hir::Pat> {
        if self.cx.ty.opt_payload(ty) != Some(self.cx.ty.never) {
            return None;
        }
        let what = self.cx.ty.nothing_of(ty).map_or("null", |n| n.word());
        let msg = format!("cannot destructure a value that is always `{what}`");
        self.cx
            .error(with_void_note(Diagnostic::error(msg, p.span), what));
        let error = self.cx.ty.error;
        Some(self.pattern(p, error, ctx))
    }

    /// `h`, which gives nothing, run for its effects, then `undefined` (of type `undefined`).
    pub(crate) fn void_as_undefined(&mut self, h: hir::Expr) -> hir::Expr {
        let span = h.span;
        let ty: TyId = self.cx.ty.undefined();
        let lit = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Lit(ast::Lit::Undefined),
            span,
        };
        let value = self.expr(&lit, Some(ty), Want::Move);
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Expr(h),
            span,
        };
        let block = hir::Block {
            stmts: vec![stmt],
            value: Some(Box::new(value)),
            span,
        };
        self.mk(hir::ExprKind::Block(block), ty, span)
    }
}

/// `d` (a read of a value that is always `what`), with where such an `undefined` often comes
/// from: the result of a call that gives nothing.
fn with_void_note(d: Diagnostic, what: &str) -> Diagnostic {
    match what {
        "undefined" => d.with_note("the result of a call that gives nothing is `undefined`"),
        _ => d,
    }
}
