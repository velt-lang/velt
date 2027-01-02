//! A union whose members, those flow narrowing leaves, are all arrays (`string | readonly
//! number[] | readonly string[]` after `Array.isArray`, or a `number[] | string[]`): read as
//! TypeScript reads it on the union (#5142).
//!
//! `length` and an element read the member's own array, in a match on the member the union
//! holds (no array is made: an indexed loop stays linear), and `for...of` is such a loop
//! (`for_tuple.rs`). The methods that don't change the array, `for await` and spreads read the
//! read-only array of the union of the members' element types, which they walk once anyway. A write or a method that changes it is refused as on any
//! read-only array, and `includes`, `indexOf` and `lastIndexOf`, whose parameter TypeScript
//! types as the intersection of the element types, are refused where those differ.
//!
//! With a `string` among the members (`string | string[]`), `length`, an element and the methods
//! both kinds have ([`BOTH_KINDS`], `union_iface.rs`) read the member's own too; `for...of` and
//! spreads don't.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, PatKind as P, TyId, TyKind, UseMode};

/// The array methods whose parameter is the element type (TypeScript: the intersection of the
/// members' element types on a union of arrays).
const ELEMENT_TAKING: [&str; 3] = ["includes", "indexOf", "lastIndexOf"];

/// The methods of a string and of an array that TypeScript calls on a `string | T[]`.
pub(super) const BOTH_KINDS: [&str; 5] = ["includes", "indexOf", "lastIndexOf", "slice", "at"];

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

    /// Does a loop over `obj` read its array members' own elements (module docs)?
    pub(crate) fn reads_array_union(&mut self, obj: &hir::Expr) -> bool {
        self.cx.union_view(obj.ty).is_none() && self.array_union_elems(obj).is_some()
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
        if self.unnamed_with_text(&obj) {
            return Ok(self.read_held_union(obj, span, |s, o| s.array_union_length(o, span)));
        }
        self.per_member_array(obj, f64_, span, &mut |s, arr| {
            if arr.ty == s.cx.ty.str_ {
                let length = ast::Ident {
                    name: "length".into(),
                    span,
                };
                return s.member_of(arr, &length, Want::Borrow, span);
            }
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
        // (A field narrowed to its arrays is such a value too: a view of them took a list for each read.)
        let unnamed = !is_place(&obj)
            && self.cx.union_view(obj.ty).is_none()
            && self.indexed_union_elems(&obj).is_some();
        if want != Want::BorrowMut && unnamed {
            return Ok(
                self.read_held_union(obj, span, |s, o| s.held_union_index(o, index, true, span))
            );
        }
        if want == Want::BorrowMut {
            return Err(obj);
        }
        self.held_union_index(obj, index, false, span)
    }

    /// The same of a place that ends with the read (`own`), whose element is shared.
    fn held_union_index(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        own: bool,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !is_place(&obj) || self.cx.union_view(obj.ty).is_some() {
            return Err(obj);
        }
        let Some(elems) = self.indexed_union_elems(&obj) else {
            return Err(obj);
        };
        let ty = self.cx.union_of(&elems, false, span);
        let key = self.expr(index, None, Want::Borrow);
        Ok(self.with_temp("<index>", key, index.span, span, |s, k| {
            let read = s.per_member_array(obj, ty, span, &mut |s, arr| {
                let h = s.index_of(arr, k, Want::Borrow, span);
                let h = match own {
                    true => s.owned_operand(h),
                    false => h,
                };
                s.coerce(h, ty)
            });
            match read {
                Ok(h) => h,
                Err(_) => s.error_expr(span),
            }
        }))
    }

    /// Is `obj` a value no variable or field holds (`names()`), of a union with a `string` that
    /// is read as one value (`union_array_view`)? (The length of one of arrays alone: `text_or_array_length`.)
    fn unnamed_with_text(&mut self, obj: &hir::Expr) -> bool {
        !is_place(obj)
            && self.array_union_elems(obj).is_none()
            && self.indexed_union_elems(obj).is_some()
    }

    /// `read` of `obj` held in a hidden local.
    fn read_held_union(
        &mut self,
        obj: hir::Expr,
        span: Span,
        read: impl FnOnce(&mut Self, hir::Expr) -> Result<hir::Expr, hir::Expr>,
    ) -> hir::Expr {
        self.with_temp("<union>", obj, span, span, |s, o| {
            let o = s.expr(o, None, Want::Borrow);
            match read(s, o) {
                Ok(h) => h,
                Err(_) => s.error_expr(span),
            }
        })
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
        if self.indexed_union_elems(&obj).is_none() {
            return Err(obj);
        }
        let live =
            (self.typed_variants(&obj)).unwrap_or_else(|| (0..members.len() as u32).collect());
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
    pub(in crate::body) fn union_with_array(&mut self, t: TyId) -> bool {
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
    pub(in crate::body) fn array_union_elems(&mut self, obj: &hir::Expr) -> Option<Vec<TyId>> {
        let str_ = self.cx.ty.str_;
        let live = self.live_members(obj)?;
        if live.contains(&str_) {
            return None;
        }
        self.indexed_union_elems(obj)
    }

    /// The same where a member may be a `string` too, whose element is one.
    pub(super) fn indexed_union_elems(&mut self, obj: &hir::Expr) -> Option<Vec<TyId>> {
        let live = self.live_members(obj)?;
        let mut elems = Vec::with_capacity(live.len());
        for m in live {
            let m = self.cx.ty.mutable_twin(m);
            match *self.cx.ty.kind(m) {
                TyKind::Array(e) => elems.push(e),
                TyKind::Str => elems.push(m),
                _ => return None,
            }
        }
        Some(elems)
    }

    /// The members `obj` (of a union type) may still hold, when they are two or more.
    fn live_members(&mut self, obj: &hir::Expr) -> Option<Vec<TyId>> {
        let members = self.cx.union_members(obj.ty)?;
        let live = match self.typed_variants(obj) {
            Some(vs) => vs.iter().map(|&v| members[v as usize]).collect(),
            None => members,
        };
        (live.len() >= 2).then_some(live)
    }
}
