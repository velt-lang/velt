//! `+a`, `-a` and `a < b` of class instances: JavaScript asks each for its primitive with the
//! hint `"number"`: its `[Symbol.toPrimitive]("number")`, else its `valueOf()`. Each is a direct
//! call of the method, so what it throws reaches a `catch` as from any other call.

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// How a value is asked for its primitive.
#[derive(Clone, Copy, PartialEq)]
enum Asked {
    /// It is one.
    Itself,
    ValueOf,
    ToPrimitive,
}

impl FnCx<'_, '_> {
    /// How a `t` is asked, `None` where it has no primitive that is known here.
    fn asked(&mut self, t: TyId) -> Option<Asked> {
        if self.primitive_ty(t) {
            return Some(Asked::Itself);
        }
        let (c, _) = self.adt_of(t)?;
        if self.cx.prelude_adt("Date") == Some(c) {
            return Some(Asked::ValueOf);
        }
        self.cx.class_of(t)?;
        if self.has_to_primitive(c)? {
            return Some(Asked::ToPrimitive);
        }
        if !self.concat_value_of_class(t) {
            return None;
        }
        // A subclass's `[Symbol.toPrimitive]` would be asked instead: not known by the type.
        let subclasses = self.class_subclasses(t).unwrap_or_default();
        let plain = |s: &mut Self, d| s.has_to_primitive(d) == Some(false);
        (subclasses.into_iter().all(|d| plain(self, d))).then_some(Asked::ValueOf)
    }

    /// Has class `c` a `[Symbol.toPrimitive]` that gives a primitive? `None`: one that can't be
    /// called with the hint alone, or that gives anything else.
    fn has_to_primitive(&mut self, c: hir::DefId) -> Option<bool> {
        let n = self.cx.adt(c).map_or(0, |a| a.generics.len());
        let params: Vec<_> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let Some((ret, arity)) = self.callable_method(c, &params, "[Symbol.toPrimitive]") else {
            return Some(false);
        };
        let members = self.cx.union_members(ret).unwrap_or_else(|| vec![ret]);
        let primitive = members.into_iter().all(|m| self.primitive_ty(m));
        (arity <= 1 && primitive).then_some(true)
    }

    /// The primitive of `h`, asked as `how` says.
    fn ask(&mut self, h: hir::Expr, how: Asked) -> hir::Expr {
        let span = h.span;
        let (name, args) = match how {
            Asked::Itself => return h,
            Asked::ValueOf => ("valueOf", vec![]),
            Asked::ToPrimitive => {
                let hint = ast::ExprKind::Lit(ast::Lit::Str("number".into()));
                ("[Symbol.toPrimitive]", vec![synth(hint, span)])
            }
        };
        let prop = ast::Ident {
            name: name.into(),
            span,
        };
        self.method_call_on(h, &prop, &[], &args, None, span)
    }

    /// The operand `h` of a unary `+` or `-`: its primitive where it is a class instance that has
    /// one, else `h`. A `-` needs a number: `Number()` of any other.
    pub(super) fn primitive_operand(&mut self, h: hir::Expr, minus: bool) -> hir::Expr {
        let how = match self.asked(h.ty) {
            // (`+date` is `Number(date)` already.)
            None | Some(Asked::Itself) => return h,
            Some(how) => how,
        };
        let v = self.ask(h, how);
        match minus {
            true => self.as_number(v),
            false => v,
        }
    }

    /// `Number(h)` of a primitive `h`, `h` where it is a number.
    fn as_number(&mut self, h: hir::Expr) -> hir::Expr {
        let t = self.cx.widened(h.ty);
        if self.cx.ty.is_numeric(t) || self.cx.ty.is_bottom(t) {
            return h;
        }
        let span = h.span;
        match self.cx.prelude_fn("Number") {
            Some(d) => self.number_of(d, h, span),
            None => h,
        }
    }

    /// `l op r` (`op` one of `<`, `>`, `<=`, `>=`) where a class instance has a primitive that is
    /// compared. `Err` gives the operands back.
    pub(super) fn value_of_ordering(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        let date = self.cx.prelude_adt("Date");
        let dates = [l.ty, r.ty].map(|t| date.is_some() && self.adt_of(t).map(|(d, _)| d) == date);
        let (Some(lh), Some(rh)) = (self.asked(l.ty), self.asked(r.ty)) else {
            return Err(Box::new((l, r)));
        };
        // (Two `Date`s are compared by std's own rule.)
        if (lh, rh) == (Asked::Itself, Asked::Itself) || dates == [true, true] {
            return Err(Box::new((l, r)));
        }
        // Both operands are evaluated before either is asked: held where evaluating the right one
        // may change the left one, or where the left one's method may change what is read for the
        // right one.
        let fixed = matches!(r.kind, hir::ExprKind::Lit(_)) || self.const_local(&r);
        let held = lh != Asked::Itself && !fixed || crate::effects::may_change_memory(&r);
        let mut stmts = vec![];
        let (l, r) = match held {
            true => {
                let l = self.temp_ident("#left", l, &mut stmts);
                let r = self.temp_ident("#right", r, &mut stmts);
                (
                    self.expr(&l, None, Want::Borrow),
                    self.expr(&r, None, Want::Borrow),
                )
            }
            false => (l, r),
        };
        let (a, b) = (self.ask(l, lh), self.ask(r, rh));
        let e = self.primitive_ordering(op, a, b, span);
        Ok(self.with_temps_value(stmts, e))
    }

    /// `a op b` of two primitives: two strings as text, anything else as numbers.
    fn primitive_ordering(
        &mut self,
        op: ast::BinaryOp,
        a: hir::Expr,
        b: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
        let types = [&a, &b].map(|h| self.cx.widened(h.ty));
        if types == [str_, str_] || types.iter().any(|t| self.cx.ty.is_bottom(*t)) {
            return self.binary_checked(op, a, b, span);
        }
        if types.iter().any(|t| self.cx.union_members(*t).is_some()) {
            // One that may be text or a number: tested as it is compared.
            let mixed = self.cx.union_of(&[str_, f64_], false, span);
            let (a, b) = (self.coerce(a, mixed), self.coerce(b, mixed));
            return match self.text_or_number_ordering(op, a, b, span) {
                Ok(h) => h,
                Err(ab) => self.binary_checked(op, ab.0, ab.1, span),
            };
        }
        let (a, b) = (self.as_number(a), self.as_number(b));
        self.binary_checked(op, a, b, span)
    }
}
