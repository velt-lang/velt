//! A promise that may be missing (`Promise<number> | undefined`, `number | Promise<number> | null`)
//! given where an `R | Promise<R>` with `R = unknown` is expected (#6259): the promise is the union's
//! promise, which an `await` of the union awaits, and a nothing is a value of the `unknown`. Taken
//! whole, the `unknown` would hold the promise.

use super::union_coerce::outer_mode;
use crate::any::Dynamic;
use crate::body::places::seen_place;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Nothing, TyId, UseMode};

impl FnCx<'_, '_> {
    /// `h` as the union `exp` of the members `targets` (module docs); `Err` gives `h` back when it
    /// is no such value or the union no such union.
    pub(super) fn maybe_promise_to_union(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        targets: &[TyId],
    ) -> Result<hir::Expr, hir::Expr> {
        let promise = |s: &Self, t: TyId| s.cx.ty.promise_payload(t).is_some();
        let sty = h.ty;
        let any = targets
            .iter()
            .position(|&t| matches!(self.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Unknown)));
        let (Some(any), Some(inner)) = (any, self.cx.ty.core(sty)) else {
            return Err(h);
        };
        let members = self.cx.union_members(inner).unwrap_or_else(|| vec![inner]);
        if inner == sty
            || !targets.iter().any(|&t| promise(self, t))
            || !members.iter().any(|&m| promise(self, m))
        {
            return Err(h);
        }
        let span = h.span;
        let consume = !seen_place(&h) || outer_mode(&h) == Some(UseMode::Move);
        let (bind, value) = self.member_binding(inner, consume, span);
        let Ok(present) = self.coerce_to_union(value, exp) else {
            return Err(h);
        };
        let mut arms = vec![];
        for n in (self.cx.ty.nothing_of(sty).into_iter()).flat_map(Nothing::each) {
            let nothing = self.dynamic_nothing(n, targets[any], span);
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body: self.member_variant(any, nothing, exp, targets),
            });
        }
        arms.push(hir::Arm {
            pat: self.present_pat(bind, sty, span),
            guard: None,
            body: present,
        });
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, exp, span))
    }
}
