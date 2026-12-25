//! What a promise rejected with whose promises all reject with `any` (promise_payloads.rs), where
//! an `await` of it throws it to a `catch`, or out of a function, that takes errors of a type the
//! program's types say: the `any` taken as that type. [`FnLower::any_error_into`] tells the types
//! apart that a call through `any` may throw; a rejection may be of any type `throw` and `reject`
//! take: also one or nothing (`LoadError | null`), a literal, a symbol, a tuple, a function.

use velt_sema::hir::{Nothing, TyId, TyKind};

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::operand::proj;
use super::{cint, unit, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The rejection `v` (an `any`, owned) as the error type `to`; `None` where `to` is no `T |
    /// null` or `T | undefined`.
    pub(super) fn nullable_reason(&mut self, v: &Operand, to: TyId) -> Option<Operand> {
        let TyKind::Option(inner, nothing) = self.cx.kind(to) else {
            return None;
        };
        let any = self.cx.any_ty();
        let (avt, vt) = (self.cx.ty(any), self.cx.ty(to));
        let src = Place::local(self.copy_to_temp(v.clone(), avt));
        let dst = Place::local(self.temp(vt));
        let tag = self.any_tag_of(Operand::Copy(proj(&src, Proj::Field(1))));
        let is = match nothing {
            Nothing::Both => Rvalue::Binary(BinOp::Le, tag, cint(TAG_NULL as i128, Ty::U64)),
            n => {
                let own = if n.has_null() {
                    TAG_NULL
                } else {
                    TAG_UNDEFINED
                };
                Rvalue::Binary(BinOp::Eq, tag, cint(own as i128, Ty::U64))
            }
        };
        let is = self.rvalue_temp(Ty::Bool, is);
        let (none, some, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, none, some);
        self.switch_to(none);
        self.drop_glue(src.clone(), any);
        let n = self.none_value(to);
        self.assign(dst.clone(), Rvalue::Use(n));
        self.goto(join);
        self.switch_to(some);
        if self.cx.is_never(inner) {
            self.uncaught_error(Operand::Copy(src), any);
        } else {
            let w = self.any_error_into(Operand::Copy(src), inner);
            if !self.dead() {
                let w = self.some_of(to, w);
                self.assign(dst.clone(), Rvalue::Use(w));
                self.goto(join);
            }
        }
        self.switch_to(join);
        Some(Operand::Copy(dst))
    }

    /// The types error type `t` holds that `error_values` leaves out: itself, or its union's
    /// members.
    pub(super) fn other_reasons(&mut self, t: TyId, out: &mut Vec<TyId>) {
        if self.cx.is_union(t) {
            for m in self.union_members(t) {
                self.other_reasons(m, out);
            }
            return;
        }
        let other = matches!(
            self.cx.kind(t),
            TyKind::Literal(_) | TyKind::Symbol | TyKind::Map(..) | TyKind::FnPtr { .. }
        );
        if other {
            out.push(t);
        }
    }

    /// `any_holds_value` and the value taken out, for a type of [`Self::other_reasons`] or a tuple
    /// type: it is there as it was boxed, so its own table says so and nothing is converted. The
    /// block it isn't in, and the value; `None` for any other type.
    pub(super) fn own_reason(&mut self, p: &Place, t: TyId) -> Option<(BlockId, Operand)> {
        let any = self.cx.any_ty();
        let is = match self.cx.kind(t) {
            TyKind::Literal(l) => self.any_holds_literal(p, &l),
            TyKind::Symbol | TyKind::Map(..) | TyKind::FnPtr { .. } | TyKind::Tuple(_) => {
                let imp = self.cx.hir.any_impl()?;
                let want = self.vtable_addr(super::VtableKey::Impl(imp, t));
                let desc = Operand::Copy(proj(p, Proj::Field(1)));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want))
            }
            _ => return None,
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let v = match self.cx.kind(t) {
            TyKind::Literal(_) => {
                self.drop_glue(p.clone(), any);
                unit()
            }
            _ => self.any_take_own(p, t),
        };
        Some((no, v))
    }
}
