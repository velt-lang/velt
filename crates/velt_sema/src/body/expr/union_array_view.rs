//! A union whose members, those flow narrowing leaves, are all arrays (`string | readonly
//! number[] | readonly string[]` after `Array.isArray`, or a `number[] | string[]`): read as
//! TypeScript reads it on the union (#5142).
//!
//! `length` and an element read the member's own array, in a match on the member the union
//! holds (no array is made: an indexed loop stays linear). The methods that don't change the
//! array, `for...of` and spreads read the read-only array of the union of the members' element
//! types, which they walk once anyway. A write or a method that changes it is refused as on any
//! read-only array, and `includes`, `indexOf` and `lastIndexOf`, whose parameter TypeScript
//! types as the intersection of the element types, are refused where those differ.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, PatKind as P, TyId, TyKind, UseMode};

/// The array methods whose parameter is the element type (TypeScript: the intersection of the
/// members' element types on a union of arrays).
const ELEMENT_TAKING: [&str; 3] = ["includes", "indexOf", "lastIndexOf"];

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

    /// `xs.includes(v)` (or `indexOf`, `lastIndexOf`) on such a union whose members' element
    /// types differ: refused, as TypeScript refuses it (TS2345), with the error expression.
    pub(super) fn array_union_element_method(
        &mut self,
        recv: &hir::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<hir::Expr> {
        if !ELEMENT_TAKING.contains(&prop.name.as_str()) {
            return None;
        }
        let mut elems = self.array_union_elems(recv)?;
        elems.dedup();
        if elems.iter().all(|&e| e == elems[0]) {
            return None;
        }
        let parts: Vec<String> = elems.iter().map(|&e| self.cx.display(e)).collect();
        self.cx.error(
            Diagnostic::error(
                format!(
                    "`{}` on a union of arrays takes a value of every member's element type",
                    prop.name
                ),
                prop.span,
            )
            .with_note(format!(
                "its parameter is the intersection `{}` (TypeScript's TS2345, a `never` for different primitives)",
                parts.join(" & ")
            ))
            .with_note("narrow the union to one member first (`Array.isArray`, `typeof xs[0]`), or read it through `xs as readonly unknown[]`"),
        );
        Some(self.error_expr(span))
    }

    /// `xs.length` of such a union (a place): each member's own length, in a match on the member
    /// it holds. `Err` gives `obj` back otherwise.
    pub(super) fn array_union_length(
        &mut self,
        obj: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // Each member's length is a number in user code, as a single array's is (`numbers`).
        let (usize, f64_) = (self.cx.ty.usize, self.cx.ty.f64);
        self.per_member_array(obj, f64_, span, &mut |s, arr| {
            let n = s.intrinsic(hir::Intrinsic::ArrayLen, vec![arr], usize, span);
            s.std_number(n)
        })
    }

    /// `x.length` of a union whose members, those narrowing leaves, are strings, arrays and
    /// tuples (`string | readonly number[]`): the length of the member it holds. `Err` gives
    /// `obj` back otherwise.
    pub(super) fn text_or_array_length(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(members) = self.cx.union_members(obj.ty) else {
            return Err(obj);
        };
        let live = self.narrowed_variants(&obj);
        let sized = |s: &mut Self, m: TyId| {
            let m = s.cx.widened(m);
            s.has_length(m) || matches!(s.cx.ty.kind(m), TyKind::Tuple(_))
        };
        let all = (members.iter().enumerate())
            .filter(|(i, _)| live.as_ref().is_none_or(|l| l.contains(&(*i as u32))))
            .all(|(_, &m)| sized(self, m));
        if !all || self.cx.union_view(obj.ty).is_some() {
            return Err(obj);
        }
        if !is_place(&obj) {
            // A temporary (`parts().length`, a value narrowed to some members) is held while its
            // length is read, and dropped after it.
            return Ok(self.with_temp("<sized>", obj, span, span, |s, held| {
                let read = s.expr(held, None, Want::Borrow);
                match s.text_or_array_length(read, prop, span) {
                    Ok(n) => n,
                    Err(_) => s.error_expr(span),
                }
            }));
        }
        let f64_ = self.cx.ty.f64;
        self.map_members_in(obj, f64_, live, &mut |s, v| {
            let n = s.member_of(v, prop, Want::Borrow, span);
            s.try_coerce(n, f64_).ok()
        })
    }

    /// `xs[i]` of such a union (a place, read): the element of the member's own array, as the
    /// union of the element types; the index is evaluated once, before the match. `Err` gives
    /// `obj` back otherwise.
    pub(super) fn array_union_index(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if want == Want::BorrowMut || !is_place(&obj) || self.cx.union_view(obj.ty).is_some() {
            return Err(obj);
        }
        let Some(elems) = self.array_union_elems(&obj) else {
            return Err(obj);
        };
        let ty = self.cx.union_of(&elems, false, span);
        let key = self.expr(index, None, Want::Borrow);
        Ok(self.with_temp("<index>", key, index.span, span, |s, k| {
            let read = s.per_member_array(obj, ty, span, &mut |s, arr| {
                let h = s.index_of(arr, k, Want::Borrow, span);
                s.coerce(h, ty)
            });
            match read {
                Ok(h) => h,
                Err(_) => s.error_expr(span),
            }
        }))
    }

    /// A match on union place `obj` whose arms read each array member it may hold with `read`
    /// (as a value of type `ty`); the members narrowing ruled out are unreachable.
    fn per_member_array(
        &mut self,
        obj: hir::Expr,
        ty: TyId,
        span: Span,
        read: &mut dyn FnMut(&mut Self, hir::Expr) -> hir::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        if !is_place(&obj) || self.cx.union_view(obj.ty).is_some() {
            return Err(obj);
        }
        let (Some((def, _)), Some(members)) =
            (self.cx.union_def(obj.ty), self.cx.union_members(obj.ty))
        else {
            return Err(obj);
        };
        if self.array_union_elems(&obj).is_none() {
            return Err(obj);
        }
        let live =
            (self.narrowed_variants(&obj)).unwrap_or_else(|| (0..members.len() as u32).collect());
        let mut arms = Vec::with_capacity(live.len() + 1);
        for &v in &live {
            let m = members[v as usize];
            let b = self.new_local("<member>", m, false, span, LocalKind::Bind);
            let arr = self.mk(H::Local(b, UseMode::Borrow), m, span);
            let body = read(self, arr);
            let sub = self.pat(P::Binding(b, UseMode::Borrow), m, span);
            let args = vec![sub];
            arms.push(hir::Arm {
                pat: self.pat(
                    P::Variant {
                        def,
                        variant: v,
                        args,
                    },
                    obj.ty,
                    span,
                ),
                guard: None,
                body,
            });
        }
        if live.len() < members.len() {
            arms.push(self.unreachable_arm(obj.ty, span));
        }
        let kind = H::Match {
            scrutinee: Box::new(obj),
            arms,
        };
        Ok(self.mk(kind, ty, span))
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
