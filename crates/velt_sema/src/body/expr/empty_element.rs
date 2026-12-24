//! An element of an empty array literal (`[][0]`), which TypeScript types `never`: there is
//! none, so JavaScript reads `undefined` whatever the index (#6294). Where a value that may be
//! `undefined` is expected (`const x: any = [][0]`) and as the operand of a test (`[][0] ??
//! "d"`, `[][0] === undefined`, `typeof [][0]`) it is that `undefined`, the index evaluated.
//! Anywhere else (`const n: number = [][0]`) the read stays, and stops as one out of bounds does.

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyId};

impl FnCx<'_, '_> {
    /// `h`, or `undefined` after its index where `h` is an element of `[]`.
    pub(crate) fn empty_element(&mut self, h: hir::Expr) -> hir::Expr {
        match h.kind {
            H::Index { base, index, .. } if is_empty_literal(&base) => {
                self.void_as_undefined(*index)
            }
            _ => h,
        }
    }

    /// `h` as an `exp` that takes `undefined`, where `h` is an element of `[]`.
    pub(super) fn empty_element_as(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if h.ty != self.cx.ty.never || !self.takes_nothing(exp) {
            return Err(h);
        }
        let h = self.empty_element(h);
        match h.ty == self.cx.ty.never {
            true => Err(h),
            false => Ok(self.coerce(h, exp)),
        }
    }
}

fn is_empty_literal(e: &hir::Expr) -> bool {
    matches!(&e.kind, H::ArrayLit(items) if items.is_empty())
}
