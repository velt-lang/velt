//! A class instance as the operand of a string `+` whose static class has no `valueOf()` while
//! subclasses of it declare one (#4494): `+` asks for the value's primitive with the hint
//! `"default"`, so JS calls the object's `valueOf()` before its `toString()`, and the object's
//! class decides which runs. `a + ""` of an `a: A` holding a `class V extends A { valueOf() {
//! return 42 } }` is `"42"`, while `String(a)` and `${a}` (hint `"string"`) call `toString()`
//! first (`velt_vir` `hooks.rs`, `push_sub_to_string`).
//!
//! The operand is tested for each such subclass, highest first: `tmp instanceof V ?
//! String(tmp.valueOf()) : ... : String(tmp)`. Only the highest class of each chain declaring
//! one is tested: its `valueOf()` is a virtual call, which reaches an override below it.

use crate::body::FnCx;
use crate::body::LocalKind;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};

use super::downcast::Instance;

impl FnCx<'_, '_> {
    /// [`Self::concat_value_of`] for a class (`h`'s type) without a `valueOf()` of its own or
    /// inherited, by the subclasses that declare one (module docs). `Err` gives `h` back when
    /// none does.
    pub(crate) fn concat_sub_value_of(
        &mut self,
        h: hir::Expr,
        what: &str,
    ) -> Result<hir::Expr, hir::Expr> {
        // Also a class or `null` (`a: A | null`), whose `null` is written as `String(null)`.
        let class_ty = match self.cx.ty.kind(h.ty) {
            TyKind::Option(inner, _) => *inner,
            _ => h.ty,
        };
        let Some((c, _)) = self.cx.class_of(class_ty) else {
            return Err(h);
        };
        if self.primitive_hooks(c).is_some() {
            return Err(h);
        }
        let mut arms: Vec<(DefId, TyId)> = vec![];
        for i in 0..self.cx.info.len() as u32 {
            let d = DefId(i);
            if d == c
                || !self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
                || !self.cx.class_extends(d, c)
                || self.primitive_hooks(d) != Some(true)
            {
                continue;
            }
            // The highest class declaring one: its base has none.
            let base = self.cx.adt(d).and_then(|a| a.base);
            let base = base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
            if base.is_some_and(|b| self.primitive_hooks(b).is_some()) {
                continue;
            }
            // A subclass whose type arguments do not follow from `h`'s type is left out.
            if let Ok(Instance::Maybe(narrowed)) = self.instance_kind(class_ty, d) {
                arms.push((d, narrowed));
            }
        }
        if arms.is_empty() {
            return Err(h);
        }
        // A library body with a dispatch over the program's classes is the program's glue.
        if self.cx.scopes[self.module].is_library {
            if let Some(d) = self.body_def {
                self.cx.glue_bodies.insert(d);
            }
        }
        let (span, str_) = (h.span, self.cx.ty.str_);
        let value = self.share_if_place(h);
        let ty = value.ty;
        let tmp = self.new_local("<concat>", ty, false, span, LocalKind::Temp);
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: tmp,
                init: Some(value),
            },
            span,
        };
        let read = |s: &mut Self| s.mk(H::Local(tmp, UseMode::Borrow), ty, span);
        let rest = read(self);
        let mut text = self.js_text(rest, what);
        for (d, narrowed) in arms.into_iter().rev() {
            let test = read(self);
            let Some(cond) = self.class_test(test, d, span) else {
                continue;
            };
            let down = read(self);
            let down = self.mk(H::Downcast(Box::new(down)), narrowed, span);
            let Some(call) = self.method_call_hir(down, "valueOf", span) else {
                continue;
            };
            let then = match call.ty == str_ {
                true => call,
                false => self.intrinsic(Intrinsic::ToString, vec![call], str_, span),
            };
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(text),
            };
            text = self.mk(kind, str_, span);
        }
        Ok(self.with_temps_value(vec![stmt], text))
    }

    /// Does class `d` (its own methods or inherited ones) convert to a primitive by a hook:
    /// `Some(true)` by a `valueOf()` returning one (callable without arguments), `Some(false)`
    /// by another `valueOf()` or a `[Symbol.toPrimitive]`, `None` by neither.
    fn primitive_hooks(&mut self, d: DefId) -> Option<bool> {
        let n = self.cx.adt(d).map_or(0, |a| a.generics.len());
        let params: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        if self
            .callable_method(d, &params, "[Symbol.toPrimitive]")
            .is_some()
        {
            return Some(false);
        }
        match self.callable_method(d, &params, "valueOf")? {
            (ret, 0) => Some(self.primitive_ty(ret)),
            _ => Some(false),
        }
    }
}
