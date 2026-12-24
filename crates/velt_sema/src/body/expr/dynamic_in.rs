//! `key in x` on an `any` `x`, or one whose type is known only per instantiation
//! (`Intrinsic::AnyHas`; velt_vir `lower/any_has.rs`, hir_encodings.md "Proxy and Reflect").

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir;
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// `key in obj` where `obj` is an `any`: `Intrinsic::AnyHas` (a proxy runs its `has`
    /// trap). `None` when `obj` is not dynamic. The key is evaluated first, as in JavaScript.
    pub(crate) fn dynamic_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_expr(rhs).ty;
        let dynamic = self.cx.dynamic(t)?;
        // A symbol constant (`KEY in o`) names the member it keys; a proxy's `has` trap sees the
        // symbol itself.
        let name = match dynamic {
            crate::any::Dynamic::Any => self.symbol_key_of(lhs),
            _ => None,
        };
        // So does a record's table of symbol keys, for a program's own symbols (#5353).
        let own = |n: &String| self.uses_proxy() || super::dynamic_write::own_symbol_key(n);
        if let Some(name) = name.filter(own) {
            self.note_dyn_members();
            let name = super::setters::synth(ast::ExprKind::Lit(ast::Lit::Str(name)), lhs.span);
            let (o, k) = (ty::Any::of(rhs.clone()), ty::Symbol::of(lhs.clone()));
            let name = ty::Str::of(name);
            let call = match self.uses_proxy() {
                true => hooks::any_has_sym(o, name, k),
                false => {
                    self.demand_any_sym();
                    hooks::any_has_sym_plain(o, name, k)
                }
            };
            return Some(call.check(self, span));
        }
        let k = match self.symbol_key_of(lhs) {
            Some(name) => self.str_lit(&name, lhs.span),
            None => self.expr(lhs, None, crate::body::Want::Borrow),
        };
        let mut obj = self.expr(rhs, None, crate::body::Want::Borrow);
        if dynamic == crate::any::Dynamic::Unknown {
            self.unknown_use_error(rhs.span);
            return Some(self.error_expr(span));
        }
        if self.cx.ty.is_bottom(k.ty) {
            return Some(self.bottom_operand(vec![], k, span));
        }
        if self.cx.ty.is_bottom(obj.ty) {
            return Some(self.bottom_operand(vec![k], obj, span));
        }
        let k = self.key_before(k, lhs, (&obj, rhs));
        crate::body::places::set_place_mode(&mut obj, hir::UseMode::Borrow);
        Some(match self.symbol_key_of(lhs) {
            Some(name) => self.any_has_symbol((obj, k), &name, lhs, span),
            None => self.any_has_string(obj, k, lhs.span, span),
        })
    }

    /// `key in obj` where `obj`'s type is known only per instantiation (`T`, `T & object`,
    /// issue #1212): `Intrinsic::AnyHas` on the value boxed as an `any`. `None` for any other
    /// `obj`.
    pub(crate) fn generic_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_expr(rhs).ty;
        if !self.per_instance(t) {
            return None;
        }
        let k = match self.symbol_key_of(lhs) {
            Some(name) => self.str_lit(&name, lhs.span),
            None => self.expr(lhs, None, crate::body::Want::Borrow),
        };
        let obj = self.expr(rhs, None, crate::body::Want::Borrow);
        if self.cx.ty.is_bottom(k.ty) {
            return Some(self.bottom_operand(vec![], k, span));
        }
        if self.cx.ty.is_bottom(obj.ty) {
            return Some(self.bottom_operand(vec![k], obj, span));
        }
        let k = self.key_before(k, lhs, (&obj, rhs));
        let obj = match self.generic_as_any(obj) {
            Ok(boxed) => boxed,
            Err(_) => return Some(self.error_expr(span)),
        };
        Some(match self.symbol_key_of(lhs) {
            Some(name) => self.any_has_symbol((obj, k), &name, lhs, span),
            None => self.any_has_string(obj, k, lhs.span, span),
        })
    }

    /// The key `k` of `k in obj` (written `lhs` and `rhs`): its value before the object's code
    /// runs, where that may assign the variable, field or element `k` is.
    fn key_before(
        &mut self,
        k: hir::Expr,
        lhs: &ast::Expr,
        (obj, rhs): (&hir::Expr, &ast::Expr),
    ) -> hir::Expr {
        if quiet_read(obj, rhs) || !self.may_assign(rhs, lhs) {
            return k;
        }
        self.share_if_place(k)
    }

    /// May evaluating `e` assign what `target` reads? A local variable stays as it is that neither
    /// `e` nor a closure of this function or one around it assigns, nor a function around this
    /// one (which may go on while `e` is awaited).
    fn may_assign(&self, e: &ast::Expr, target: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &super::object_builtins::strip_parens(target).kind else {
            return true;
        };
        let mut assigned = crate::body::assigned::Assigned::default();
        crate::body::assigned::assigned_in_expr(e, &mut assigned);
        assigned.contains_key(id.name.as_str())
            || self.assigned_by_calls(&id.name)
            || (self.outer.iter()).any(|f| {
                f.closure_assigned.contains_key(&id.name) || f.assign_ends.contains_key(&id.name)
            })
    }

    /// Is this body the standard library's?
    fn in_std(&self) -> bool {
        self.cx.scopes[self.module].is_std
    }

    /// `k in obj` of a checked key and `any` (`Intrinsic::AnyHas`).
    pub(super) fn any_has(
        &mut self,
        obj: hir::Expr,
        k: hir::Expr,
        key_span: Span,
        span: Span,
    ) -> hir::Expr {
        self.any_has_in((obj, k), key_span, None, span)
    }

    /// [`Self::any_has`] of the symbol constant `lhs`, whose member is kept under `name` (`k`): a
    /// well-known one goes along, as a record keeps its symbol keys apart from a string key
    /// spelled so.
    fn any_has_symbol(
        &mut self,
        (obj, k): (hir::Expr, hir::Expr),
        name: &str,
        lhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let known = name.starts_with("[Symbol.") && !self.in_std();
        let symbol = known.then(|| self.expr(lhs, None, crate::body::Want::Borrow));
        let symbol = symbol.map(|s| {
            let t = self.cx.ty.intern(hir::TyKind::Symbol);
            self.coerce(s, t)
        });
        self.any_has_in((obj, k), lhs.span, symbol, span)
    }

    /// [`Self::any_has`] of a key that is no symbol constant: a string that spells the name a
    /// well-known symbol's member is kept under (`"[Symbol.iterator]"`) finds no such member (#5612).
    /// The standard library names a symbol's member by that string.
    fn any_has_string(
        &mut self,
        obj: hir::Expr,
        k: hir::Expr,
        key_span: Span,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let string = self.mk(hir::ExprKind::Lit(hir::Lit::Bool(true)), b, span);
        let string = (!self.in_std()).then_some(string);
        self.any_has_in((obj, k), key_span, string, span)
    }

    fn any_has_in(
        &mut self,
        (obj, k): (hir::Expr, hir::Expr),
        key_span: Span,
        kind: Option<hir::Expr>,
        span: Span,
    ) -> hir::Expr {
        self.note_dyn_members();
        let str_ = self.cx.ty.str_;
        let kt = self.cx.widened(k.ty);
        let kty_of_key = k.ty;
        let k = if kt == str_ {
            self.coerce(k, str_)
        } else if self.cx.dynamic(k.ty).is_some()
            || self.cx.ty.is_numeric(kt)
            || self.string_or_symbol(k.ty)
            || (self.uses_proxy() && self.symbolic_key_type(k.ty))
        {
            self.coerce(k, obj.ty)
        } else {
            let tn = self.cx.display(k.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`in` with a `{tn}` key on an `any` is not supported yet (#823)"),
                    key_span,
                )
                .with_note("use a `string` or `number` key"),
            );
            return self.error_expr(span);
        };
        let b = self.cx.ty.bool_;
        if self.uses_proxy() && self.symbolic_key_type(kty_of_key) {
            return hooks::any_has_key(ty::Any::of(obj), ty::Any::of(k)).emit(self, b, span);
        }
        let args = [obj, k].into_iter().chain(kind).collect();
        self.any_op(hir::Intrinsic::AnyHas, args, b, span)
    }
}

/// Does reading `e`, written as `ast`, run no code: a variable, a field, an element by an index of
/// variables, literals and arithmetic on them?
fn quiet_read(e: &hir::Expr, ast: &ast::Expr) -> bool {
    match (&e.kind, &super::object_builtins::strip_parens(ast).kind) {
        (hir::ExprKind::Index { base, .. }, ast::ExprKind::Index { object, index, .. }) => {
            quiet_read(base, object) && arithmetic(index)
        }
        _ => crate::body::places::quiet_place(e),
    }
}

/// Is `e` a variable, a literal or arithmetic on them?
fn arithmetic(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &e.kind {
        E::Ident(_) | E::Lit(_) => true,
        E::Paren(x) | E::Unary { expr: x, .. } => arithmetic(x),
        E::Binary { lhs, rhs, .. } => arithmetic(lhs) && arithmetic(rhs),
        _ => false,
    }
}
