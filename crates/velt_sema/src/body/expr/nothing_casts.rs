//! Type assertions that rule out some nothings: `x as T | null` of a `T | null | undefined`,
//! `x as null` of a `T | null`, `x as T` of a value that may be both. TypeScript trusts them;
//! Velt checks them as it checks `x as T` of a `T | null` (`narrowing_casts.rs`): a nothing the
//! target has stays itself, and any other value stops with `type assertion failed`.

use velt_common::Span;

use crate::body::places::seen_place;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, UseMode};

use super::union_coerce::outer_mode;

impl FnCx<'_, '_> {
    /// `h as target` where `h` may hold a nothing `target` has no place for, or `target` is
    /// nothings alone; `Err(h)` for another cast, or one TypeScript refuses.
    pub(super) fn nothing_assertion(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let t = &self.cx.ty;
        let (Some(from), Some(core)) = (t.nothing_of(h.ty), t.core(h.ty)) else {
            return Err(h);
        };
        let (to, to_core) = (t.nothing_of(target), t.core(target).unwrap_or(target));
        let alone = to_core == t.never;
        // `x as T | null` of a `T | undefined` would turn one nothing into the other's place: it
        // is refused with what to write instead (`cast_error`).
        let apart = match to {
            Some(to) => from.meet(to).is_none(),
            None => core == t.never,
        };
        // Which nothings a type parameter's own values hold is known per instantiation only.
        if t.has_error(h.ty)
            || apart
            || self.cx.has_type_params(h.ty)
            || self.cx.has_type_params(target)
        {
            return Err(h);
        }
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let (bind, value) = self.member_binding(core, consume, span);
        let present = if alone {
            let name = self.cx.display(target);
            self.assertion_stop(&format!("the value is not of type `{name}`"), span)
        } else {
            let value = match core == to_core {
                true => value,
                false => match self.assert_value(value, to_core, span) {
                    Ok(v) => v,
                    Err(_) => return Err(h),
                },
            };
            match to {
                Some(_) => self.present_value(value, target, span),
                None => value,
            }
        };
        let mut arms = vec![hir::Arm {
            pat: self.present_pat(bind, h.ty, span),
            guard: None,
            body: present,
        }];
        for n in from.each() {
            let body = match to.is_some_and(|to| n.within(to)) {
                true => self.nothing_value(n, target, span),
                false => self.assertion_stop(&format!("the value is {}", n.word()), span),
            };
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, h.ty, span),
                guard: None,
                body,
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, target, span))
    }

    /// The panic of a type assertion that does not hold.
    pub(super) fn assertion_stop(&mut self, why: &str, span: Span) -> hir::Expr {
        let msg = self.str_lit(&format!("TypeError: type assertion failed: {why}"), span);
        let never = self.cx.ty.never;
        self.intrinsic(Intrinsic::Panic, vec![msg], never, span)
    }
}
