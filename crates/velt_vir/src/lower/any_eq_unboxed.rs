//! `x === v` of an `any` and a boolean, string or symbol converted to `any` for the compare
//! (`vnode.type === Text`, `element === false`), and `x === null` / `x === undefined`: no heap
//! box for `v`.
//!
//! Converting `v` would box it (adt.rs `value_to_dyn`) only for `any_compare` (any_eq.rs) to
//! read it back and free it. Its descriptor is known here, so the compare is the one that
//! function makes for it: the same descriptor compares with the type's own `===` (descriptor
//! slot `AnySame`, here called directly with the address of a copy of `v` on the stack);
//! another descriptor is never equal, since a boolean, a string or a symbol is not a number
//! (compared across widths), an object (compared by identity), a function or a promise.
//! `null` and `undefined` are `x`'s tag (any.rs `any_tag`: options are unpacked when boxed, so
//! a dynamic `null` is `TAG_NULL` and a dynamic `undefined` `TAG_UNDEFINED`).

use velt_sema::hir::{self, Nothing, TyKind};

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::any_eq::AnyCmp;
use super::glue::VtableKey;
use super::unset_reads::unshared;
use super::{cint, FnLower, Glue};
use crate::vir::{BinOp, Operand, Place, Rvalue, Ty};

/// The `mode` argument of `AnySame` for `===` (any_eq.rs `ANY_SAME_STRICT`).
const STRICT: i128 = 0;

/// What one operand of a strict compare is, when it needs no box.
#[derive(Clone, Copy)]
enum Unboxed<'e> {
    /// The literal `null` or `undefined` made dynamic: the tag every such value has.
    Nothing(u64),
    /// A boolean or string literal, or a variable holding a boolean or a symbol (read without
    /// a share), made dynamic through implementation `impl_index`.
    Value(&'e hir::Expr, u32),
    /// Any other boolean, number, string or symbol made dynamic: a field, a call, a string
    /// variable, a number.
    Typed(&'e hir::Expr, u32),
}

impl FnLower<'_, '_> {
    /// `a === b` of two `any`s, one of them a conversion [`Unboxed`] takes, or `None`.
    pub(super) fn any_strict_eq_unboxed(
        &mut self,
        a: &hir::Expr,
        b: &hir::Expr,
    ) -> Option<Operand> {
        let (typed_right, u) = match (self.unboxed(b), self.unboxed(a)) {
            (Some(u), _) => (true, u),
            (None, Some(u)) => (false, u),
            _ => return None,
        };
        if let Unboxed::Typed(e, impl_index) = u {
            return Some(self.any_strict_eq_typed((a, b), typed_right, (e, impl_index)));
        }
        let other = if typed_right { a } else { b };
        let other_ty = self.sub(other.ty);
        // Left to right: a variable on the left is read before the right operand runs (which
        // may assign it), one on the right after the left.
        let typed = |lw: &mut Self| match u {
            Unboxed::Nothing(_) | Unboxed::Typed(..) => None,
            Unboxed::Value(e, impl_index) => {
                let cty = lw.sub(e.ty);
                let vt = lw.cx.ty(cty);
                let x = lw.expr(e);
                Some((lw.copy_to_temp(x, vt), cty, impl_index))
            }
        };
        let early = if typed_right { None } else { typed(self) };
        let v = self.expr(other);
        if self.dead() {
            return Some(Operand::Const(crate::vir::Const::Bool(false), Ty::Bool));
        }
        let held = if typed_right { typed(self) } else { early };
        let (data, desc) = self.any_parts(v, other_ty);
        let Some((t, cty, impl_index)) = held else {
            let Unboxed::Nothing(want) = u else {
                super::ice("an unboxed compare without its value")
            };
            let tag = self.any_tag_of(desc);
            let want = cint(want as i128, Ty::U64);
            return Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want)));
        };
        let want = self.vtable_addr(VtableKey::Impl(impl_index, cty));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want));
        let out = Place::local(self.temp(Ty::Bool));
        let f = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(f));
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(same, yes, done);
        self.switch_to(yes);
        let at = self.addr(Place::local(t));
        let r = self.call_glue(Glue::AnySame, cty, vec![data, at, cint(STRICT, Ty::U8)]);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// `e` as an operand of `===` that needs no box (module docs), or `None`.
    fn unboxed<'e>(&mut self, e: &'e hir::Expr) -> Option<Unboxed<'e>> {
        let hir::ExprKind::ToDyn { expr, impl_index } = &e.kind else {
            return None;
        };
        let ty = self.sub(e.ty);
        if !self.cx.is_any_impl(*impl_index) || !self.cx.is_dynamic(ty) {
            return None;
        }
        if matches!(expr.kind, hir::ExprKind::Lit(hir::Lit::Null)) {
            // `null` (or `null | undefined`, which `any_nothing_into` makes `null`) or
            // `undefined`, as the conversion makes it.
            let nt = self.sub(expr.ty);
            return match self.cx.kind(nt) {
                TyKind::Option(_, Nothing::Undefined) => Some(Unboxed::Nothing(TAG_UNDEFINED)),
                TyKind::Option(..) => Some(Unboxed::Nothing(TAG_NULL)),
                _ => None,
            };
        }
        // The type sema gave it, not a type parameter's instance (`make_dyn` unpacks those).
        if !matches!(
            self.cx.kind(expr.ty),
            TyKind::Bool | TyKind::Str | TyKind::Symbol | TyKind::Int(_) | TyKind::Float(_)
        ) {
            return None;
        }
        let read = unshared(expr);
        let cty = self.sub(read.ty);
        if self.cx.boxed(cty) || self.cx.is_class(cty) || self.cx.mentions_ph(cty) {
            return None;
        }
        // A literal, or a variable holding nothing to drop (a boolean, a symbol), which a read
        // by copy neither moves nor shares.
        let simple = match read.kind {
            hir::ExprKind::Lit(hir::Lit::Bool(_) | hir::Lit::Str(_)) => true,
            hir::ExprKind::Local(..) | hir::ExprKind::Global(_) => !self.cx.needs_drop(cty),
            _ => false,
        };
        let number = matches!(self.cx.kind(cty), TyKind::Int(_) | TyKind::Float(_));
        Some(match simple && !number {
            true => Unboxed::Value(read, *impl_index),
            false => Unboxed::Typed(expr, *impl_index),
        })
    }

    /// `a === b` where the right operand (`typed_right`) or the left one is `typed` made dynamic
    /// ([`Unboxed::Typed`]): it is compared where it is. In the order written, the left operand
    /// held while the right one runs, which may write where it was read from.
    fn any_strict_eq_typed(
        &mut self,
        (a, b): (&hir::Expr, &hir::Expr),
        typed_right: bool,
        (typed, impl_index): (&hir::Expr, u32),
    ) -> Operand {
        let t = self.sub(typed.ty);
        let (x, v) = if typed_right {
            let later = self.later_of(typed);
            let x = self.expr_held_compared(a, later);
            (x, self.expr(typed))
        } else {
            let later = self.later_of(b);
            let v = self.expr_held_compared(typed, later);
            (self.expr(b), v)
        };
        let dynamic = self.sub(if typed_right { a.ty } else { b.ty });
        let (data, desc) = self.any_parts(x, dynamic);
        let v = self.place_of(v, t);
        let at = self.addr(v);
        let table = self.vtable_addr(VtableKey::Impl(impl_index, t));
        if matches!(self.cx.kind(t), TyKind::Int(_) | TyKind::Float(_)) {
            // Numbers of every width compare by value: both tables tell how to read theirs.
            return self.any_compare(&data, &desc, &at, &table, AnyCmp::Strict, false);
        }
        let out = Place::local(self.temp(Ty::Bool));
        let f = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(f));
        let done = self.new_block();
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        self.when(same, done);
        let r = self.call_glue(Glue::AnySame, t, vec![data, at, cint(STRICT, Ty::U8)]);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }
}
