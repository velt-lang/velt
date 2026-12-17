//! A union whose members, those flow narrowing leaves, are all arrays (`string | readonly
//! number[] | readonly string[]` after `Array.isArray`, or a `number[] | string[]`): read as the
//! read-only array of the union of their elements (#5142). Its `length`, an element and the
//! methods that don't change it read as TypeScript reads them on the union; a write or a
//! mutating method is refused as on any read-only array.

use velt_common::Span;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `obj` as the read-only array of its array members' elements, when it is a read of such a
    /// union; else `obj` itself.
    pub(crate) fn array_union_read(&mut self, obj: hir::Expr, want: Want, span: Span) -> hir::Expr {
        if want == Want::BorrowMut {
            return obj;
        }
        match self.array_union_view(obj, span) {
            Ok(h) | Err(h) => h,
        }
    }

    /// `obj` as that read-only array; `Err` gives `obj` back when it is no such union (or
    /// doesn't convert).
    pub(super) fn array_union_view(
        &mut self,
        obj: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(elems) = self.array_union_elems(&obj) else {
            return Err(obj);
        };
        let e = self.cx.union_of(&elems, false, span);
        let view = self.cx.ty.readonly_array(e);
        self.try_coerce(obj, view)
    }

    /// Is `t` a union with an array member?
    pub(super) fn union_with_array(&mut self, t: TyId) -> bool {
        let Some(members) = self.cx.union_members(t) else {
            return false;
        };
        members.into_iter().any(|m| {
            let m = self.cx.ty.mutable_twin(m);
            matches!(self.cx.ty.kind(m), TyKind::Array(_))
        })
    }

    /// The element types of the members `obj` (of a union type) may still hold, when they are
    /// two or more and all arrays.
    fn array_union_elems(&mut self, obj: &hir::Expr) -> Option<Vec<TyId>> {
        let members = self.cx.union_members(obj.ty)?;
        let live =
            (self.narrowed_variants(obj)).unwrap_or_else(|| (0..members.len() as u32).collect());
        if live.len() < 2 {
            return None;
        }
        let mut elems = Vec::with_capacity(live.len());
        for &v in &live {
            let m = self.cx.ty.mutable_twin(members[v as usize]);
            match *self.cx.ty.kind(m) {
                TyKind::Array(e) => elems.push(e),
                _ => return None,
            }
        }
        Some(elems)
    }
}
