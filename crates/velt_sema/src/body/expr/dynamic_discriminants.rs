//! A dynamic value converted to a union of several interface or object types told apart by
//! literal fields (sigx's `AsyncState<T>`: `AsyncIdle<T> | AsyncReady<T> | … | AsyncStateBase<T>
//! & { state: "errored" } & { hasValue: true }`, #924): each such member is tested by its literal
//! fields, read through the `any` (`x.state === "errored" && x.hasValue === true`), as a
//! TypeScript narrowing tells the members apart, then converted to that member with its own
//! run-time check (`AnyTo`, as `x as AsyncIdle<T>` converts). Only where the tests are exclusive:
//! every other such member has one of those fields with another literal type, so a value passes
//! at most one of them. A primitive, array or function member keeps its own test, which no
//! object passes.

use velt_common::Span;

use crate::body::{FnCx, LocalId};
use crate::hir::{self, ExprKind as H, Intrinsic, LitValue, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// The test that the dynamic value in `tmp` (of type `dty`) holds the interface or object
    /// type member `m` of `members`, by its literal fields, and the value converted to `m`
    /// (module docs). `None` when `m` has no such fields, or another member has them too.
    pub(super) fn discriminated_member_test(
        &mut self,
        tmp: LocalId,
        dty: TyId,
        m: TyId,
        members: &[TyId],
        span: Span,
    ) -> Option<(hir::Expr, hir::Expr)> {
        let mine = self.literal_fields(m)?;
        if mine.is_empty() {
            return None;
        }
        for &o in members.iter().filter(|&&o| o != m) {
            if self.literal_fields(o).is_none() {
                continue;
            }
            let differs = mine.iter().any(|(f, l)| {
                (self.cx.member_field_ty(o, f))
                    .and_then(|t| self.cx.lit_value(t))
                    .is_some_and(|ol| ol != *l)
            });
            if !differs {
                return None;
            }
        }
        let any = self.any_ty()?;
        let b = self.cx.ty.bool_;
        let mut tests = vec![];
        for (f, l) in &mine {
            let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
            let key = self.key_lit(f, span);
            let got = self.any_op(Intrinsic::AnyGet, vec![x, key], any, span);
            let base = self.base_lit_expr(l, span);
            let want = self.coerce(base, any);
            tests.push(self.intrinsic(Intrinsic::AnyStrictEq, vec![got, want], b, span));
        }
        let first = tests.remove(0);
        let test = tests.into_iter().fold(first, |lhs, rhs| {
            let kind = H::Logical {
                op: hir::LogicOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
            self.mk(kind, b, span)
        });
        let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
        let share = self.intrinsic(Intrinsic::Share, vec![x], dty, span);
        // Converted as `x as M` converts it (an object of another object type is filled or
        // viewed, an interface value converts through its implementation).
        let value = self.cast_dynamic(share, m);
        Some((test, value))
    }

    /// The fields of the interface or object type `t` that have a literal type (a string, a
    /// boolean or a number), with their literals; `None` for another type.
    fn literal_fields(&mut self, t: TyId) -> Option<Vec<(String, LitValue)>> {
        let names: Vec<String> = match self.cx.iface_member(t) {
            Some((d, _)) => (self.cx.iface(d)?.fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            None => {
                let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
                    return None;
                };
                if !self.cx.is_object_type(t) {
                    return None;
                }
                (self.cx.adt(d)?.fields.iter())
                    .map(|f| f.name.clone())
                    .collect()
            }
        };
        let mut out = vec![];
        for n in names {
            let Some(l) = (self.cx.member_field_ty(t, &n)).and_then(|ft| self.cx.lit_value(ft))
            else {
                continue;
            };
            if matches!(l, LitValue::Str(_) | LitValue::Bool(_) | LitValue::Int(..)) {
                out.push((n, l));
            }
        }
        Some(out)
    }
}
