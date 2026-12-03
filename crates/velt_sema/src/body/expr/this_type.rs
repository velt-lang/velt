//! The polymorphic `this` type as a method's result (`register(): this { ...; return this; }`,
//! https://veltlang.com/docs/reference/classes/ "Returning `this`"). The signature resolves `this` to the class
//! declaring the method (`resolve::TyEnv::this_ty`); a call on a receiver of a subclass gives
//! the receiver's own type, as in TypeScript, so chained calls keep the subclass's methods.
//!
//! That conversion is a `Downcast` of the result, which is sound because such a method can only
//! return `this` itself: `return this;`, or the result of another `this`-returning method called
//! on `this` (checked by `check_this_return`; anything else is TypeScript's TS2322).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The receiver's type and whether it is `this` (`is_this_value`), for `this_result`. A
    /// value of a type parameter read as its class bound (`class_bound`, an `Upcast`) has the
    /// parameter's type.
    pub(super) fn this_recv(&self, recv: &hir::Expr) -> (TyId, bool) {
        let ty = match &recv.kind {
            H::Upcast(x) if matches!(self.cx.ty.kind(x.ty), TyKind::Param(_)) => x.ty,
            _ => recv.ty,
        };
        (ty, self.is_this_value(recv))
    }

    /// The call `call` of method `def` on a receiver of type `to` (before its conversion to the
    /// declaring class; `on_this`: the receiver is `this`): when `def` returns `this`, typed as
    /// the receiver's class.
    pub(super) fn this_result(
        &mut self,
        call: hir::Expr,
        def: DefId,
        (to, on_this): (TyId, bool),
    ) -> hir::Expr {
        if !self.cx.fn_info(def).returns_this() {
            return call;
        }
        if on_this {
            self.this_calls.insert(call.span);
        }
        if crate::hand_back::hands_back(self.cx, def) {
            return self.hand_back_call(call, Some(def), to);
        }
        // A receiver of a type parameter bounded by the class (`x: T` with `T extends Base`)
        // gives `T`, as in TypeScript: each instance downcasts to its own class.
        if to == call.ty
            || self.cx.ty.is_bottom(call.ty)
            || !matches!(self.cx.ty.kind(to), TyKind::Adt(..) | TyKind::Param(..))
        {
            return call;
        }
        let span = call.span;
        self.mk(H::Downcast(Box::new(call)), to, span)
    }

    /// Is `h` the method's `this` (or a `this`-returning method's result on it)?
    fn is_this_value(&self, h: &hir::Expr) -> bool {
        if self.this_casts.contains(&h.span) {
            return false;
        }
        if self.this_asserted.contains(&h.span) && self.outer.is_empty() {
            return true;
        }
        match &h.kind {
            H::Local(l, _) => {
                self.outer.is_empty()
                    && (self.local_kind(*l) == LocalKind::This || self.this_aliases.contains(l))
            }
            H::Upcast(x) | H::Downcast(x) => self.is_this_value(x),
            // `c ? this : this` (#3805).
            H::If { then, els, .. } => self.is_this_value(then) && self.is_this_value(els),
            H::Call { callee, .. } => {
                self.this_calls.contains(&h.span)
                    || self.outer.is_empty() && self.is_this_closure_call(callee)
            }
            // A call that hands back its receiver (`hand_back`), the receiver being `this`.
            H::Block(b) if self.is_hand_back(h) && self.this_calls.contains(&h.span) => {
                b.value.as_deref().is_some_and(|v| self.is_this_value(v))
            }
            _ => false,
        }
    }

    /// `const local: ty = init` (`kind`, `init` checked as `h`): a `const` holding `this` is
    /// `this` (TypeScript types it `this`), so a method returning `this` may return it, and so
    /// is a `const` holding such a `const`. Not with a written type other than `this` (`const
    /// r: A = this`), which TypeScript types as the class (as it does `this as A`, `cast`).
    pub(crate) fn note_this_alias(
        &mut self,
        (local, name): (hir::LocalId, Span),
        kind: LocalKind,
        ty: Option<&ast::TypeExpr>,
        h: Option<&hir::Expr>,
    ) {
        let typed_this = ty.is_none_or(is_this_written) && !self.this_defaulted.contains(&name);
        // A `let` TypeScript types `this` too; it stays `this` while the body assigns it
        // nothing else (`r = this` only, #3805).
        let fixed = match kind {
            LocalKind::Const => true,
            LocalKind::Let => self.f.assigned_but_this.as_ref().is_some_and(|names| {
                !names.contains(self.f.locals[local.0 as usize].name.as_str())
            }),
            _ => false,
        };
        if let (LocalKind::Const, true, Some(H::ArrayLit(xs))) =
            (kind, typed_this, h.map(|h| &h.kind))
        {
            let name = self.f.locals[local.0 as usize].name.as_str();
            if self.f.destructured_only.contains(name) && xs.iter().all(|x| self.is_this_value(x)) {
                self.f.this_arrays.insert(local, xs.len());
            }
        }
        if kind == LocalKind::Const && h.is_some_and(|h| self.this_cast_spans.contains(&h.span)) {
            self.this_cast_consts.insert(local);
        }
        if fixed && typed_this && h.is_some_and(|h| self.is_this_value(h)) {
            self.this_aliases.insert(local);
        }
    }

    /// The bindings of pattern `p` declared under a default (`[r = o]`, `{ a: [r] = d }`): TypeScript
    /// types each with the default's type too (`this | A` for `const [r = o] = [this]`), so none
    /// is `this`, even where the default never applies and is left out (`literal_patterns`).
    pub(crate) fn note_defaulted_bindings(&mut self, p: &ast::Pattern) {
        defaulted(p, false, &mut self.this_defaulted);
    }

    /// `h`, checked from `… as ty`: when it is `this` and `ty` is not `this`, it is typed as
    /// the class from now on, as in TypeScript (`return this as A;` is TS2322). Cast back to
    /// `this` (`this as A as this`), it is `this` again.
    pub(super) fn note_this_cast(&mut self, ty: &ast::TypeExpr, h: &hir::Expr) {
        if is_this_written(ty) {
            self.this_casts.remove(&h.span);
        } else if self.is_this_value(h) {
            self.this_casts.insert(h.span);
        }
    }

    /// `return h;` in the body: in a method returning `this`, `h` must be `this`.
    pub(crate) fn check_this_return(&mut self, h: &hir::Expr, ret: TyId, span: Span) {
        let Some(d) = self.body_def else {
            return;
        };
        if !self.outer.is_empty() || !self.cx.fn_info(d).returns_this() {
            return;
        }
        if self.is_this_value(h) || self.cx.ty.is_bottom(h.ty) {
            return;
        }
        let found = self.cx.display(h.ty);
        let class = self.cx.display(ret);
        let note = match self.cx.fn_info(d).inherits_this {
            true => format!(
                "TypeScript's TS2416: `{}` overrides a method returning `this` (the class of the object it is called on, which may be a subclass of `{class}`), so it must return `this` too",
                self.cx.fn_info(d).name.rsplit('.').next().unwrap_or_default()
            ),
            false => format!(
                "TypeScript's TS2322: `this` is the class of the object the method is called on, which may be a subclass of `{class}`; return `this`"
            ),
        };
        self.cx.error(
            Diagnostic::error(
                format!("type `{found}` is not assignable to type `this`"),
                span,
            )
            .with_note(note),
        );
    }
}

/// Into `out`, the spans of the bindings of `p` under a default (`under`: `p` is).
fn defaulted(p: &ast::Pattern, under: bool, out: &mut rustc_hash::FxHashSet<Span>) {
    use ast::PatternKind as P;
    match &p.kind {
        P::Ident(n) if under => _ = out.insert(n.span),
        P::Ident(_) | P::Wildcard => {}
        P::Object { fields, rest } => {
            fields.iter().for_each(|(_, p)| defaulted(p, under, out));
            rest.iter()
                .filter(|_| under)
                .for_each(|r| _ = out.insert(r.span));
        }
        P::Array { elems, rest } => {
            elems.iter().for_each(|p| defaulted(p, under, out));
            rest.iter()
                .filter(|_| under)
                .for_each(|r| _ = out.insert(r.span));
        }
        P::Default { pattern, .. } => defaulted(pattern, true, out),
    }
}

/// Is the call of `callee` with `args` `this satisfies T` (parsed as a call of the `satisfies`
/// hook, velt_syntax `SATISFIES_FN`)?
pub(super) fn is_this_satisfies(callee: &ast::Expr, args: &[ast::Expr]) -> bool {
    matches!(&callee.kind, ast::ExprKind::Ident(i) if i.name == velt_common::std_hook!(satisfies))
        && matches!(args, [a] if matches!(unparen(a).kind, ast::ExprKind::This))
}

/// `e` without the parentheses around it.
fn unparen(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) => unparen(x),
        _ => e,
    }
}

impl FnCx<'_, '_> {
    /// Is `expr as ty` a cast to `this` of a value other than `this` itself, in the body of a
    /// method declared `: this` ([`Self::this_assertion`])?
    pub(super) fn is_this_assertion(&self, expr: &ast::Expr, ty: &ast::TypeExpr) -> bool {
        is_this_written(ty)
            && self.outer.is_empty()
            && !matches!(unparen(expr).kind, ast::ExprKind::This)
            && self
                .body_def
                .is_some_and(|d| self.cx.fn_info(d).returns_this())
    }

    /// The value of `return e;` (the function's result type `ret`), checked to be `this` where
    /// [`Self::asserted_return`] says so.
    pub(crate) fn returned_checked(&mut self, e: &ast::Expr, ret: TyId) -> hir::Expr {
        match self.asserted_return(e) {
            Some(h) => h,
            None => self.returned(e, ret),
        }
    }

    /// The value of `return e;` in a method declared `: this` when `e` is `o as this` of
    /// another value, or a `const` holding one (#3805): TypeScript does not check the cast, but
    /// a call of such a method gives back its receiver (`crate::hand_back`), so the value the
    /// method returns is checked to be `this` at run time, as the class downcasts are:
    /// `o === this ? this : throw TypeError`. Elsewhere the cast is a plain one, as before.
    /// `None` for any other `return`.
    fn asserted_return(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let value = match &unparen(e).kind {
            ast::ExprKind::Cast { expr, ty } if self.is_this_assertion(expr, ty) => &**expr,
            ast::ExprKind::Ident(id) if self.outer.is_empty() => {
                let l = self.declared_local(&id.name)?;
                if !self.this_cast_consts.contains(&l) {
                    return None;
                }
                e
            }
            _ => return None,
        };
        let class = self.trial_with(|lw| lw.expr(value, None, crate::body::Want::Borrow).ty);
        class.filter(|t| self.cx.class_of(*t).is_some())?;
        Some(self.this_assertion(value, e.span))
    }

    /// `value === this ? this : <type assertion failed>` ([`Self::asserted_return`]).
    fn this_assertion(&mut self, expr: &ast::Expr, span: Span) -> hir::Expr {
        let want = crate::body::Want::Move;
        let this = made(ast::ExprKind::This, span);
        let h = self.operand_once(expr, span, |cx, v| {
            let same = made(
                ast::ExprKind::Binary {
                    op: ast::BinaryOp::StrictEq,
                    lhs: Box::new(v.clone()),
                    rhs: Box::new(this.clone()),
                },
                span,
            );
            let cond = cx.expr(&same, Some(cx.cx.ty.bool_), crate::body::Want::Borrow);
            let then = cx.expr(&this, None, want);
            let msg = "TypeError: type assertion failed: the value is not this";
            let m = cx.str_lit(msg, span);
            let never = cx.cx.ty.never;
            let els = cx.intrinsic(hir::Intrinsic::Panic, vec![m], never, span);
            let ty = then.ty;
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(els),
            };
            cx.mk(kind, ty, span)
        });
        self.this_asserted.insert(h.span);
        h
    }

    /// `this satisfies T` (`e`, [`is_this_satisfies`]): checked against `T` as any `satisfies`
    /// is, and then, of a class instance, `this` itself, as TypeScript types it (so a method
    /// returning `this` may return it, #3805).
    pub(super) fn this_satisfies(
        &mut self,
        e: &ast::Expr,
        want: crate::body::Want,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let ast::ExprKind::Call {
            callee,
            type_args,
            args,
            optional,
        } = &e.kind
        else {
            panic!("ICE: this_satisfies of a call");
        };
        let checked = self.call(callee, type_args, args, *optional, exp, span);
        if self.cx.ty.has_error(checked.ty) {
            return checked;
        }
        let this = self.expr(&args[0], None, want);
        match self.cx.class_of(this.ty) {
            Some(_) => this,
            None => checked,
        }
    }
}

/// Is `t` the written type `this`?
fn is_this_written(t: &ast::TypeExpr) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if path.len() == 1 && path[0].name == "this" && args.is_empty())
}

/// An expression made here (no source node of its own).
fn made(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}
