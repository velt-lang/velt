//! `u as G` for a generic function value type `G` (#943): an `unknown` holding a generic
//! closure made as a `G` carries the closure's table in its `any` table (glue/vtable.rs
//! `VtableKey::ClosureAny`), which gives the interface value back.
//!
//! `x as F` for a function type `F` inside a conversion lowering makes (a record's member read
//! as an object type's, #1935), when `x` holds a function of another type: the closure sema's
//! function `(f: any) => F` makes (`Program::any_fn_views`, velt_sema `dynamic_fn_views.rs`),
//! which calls the function through `any`.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::any::TAG_FUNCTION;
use super::glue::{SLOT_GENERIC_TABLE, SLOT_GENERIC_TYPE};
use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::lower::record::Overview;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// The conversion function giving the function type `ty` (`Program::any_fn_views`), looked
    /// up for each conversion lowering makes: by type, not through the list of them.
    pub(in crate::lower) fn fn_view(&mut self, ty: TyId) -> Option<DefId> {
        crate::lower::record::answer("fn_view", ty, |o| self.find_fn_view((ty, false), o))
    }

    /// The one that makes a method of an object literal, of type `ty` (velt_sema
    /// `dynamic_fn_views/method.rs`).
    pub(in crate::lower) fn method_view(&mut self, ty: TyId) -> Option<DefId> {
        crate::lower::record::answer("method_view", ty, |o| self.find_fn_view((ty, true), o))
    }

    fn find_fn_view(&mut self, (ty, method): (TyId, bool), o: Overview<'_>) -> Option<DefId> {
        if self.fn_views.is_none() {
            let hir = self.hir;
            let of = |d: DefId| match hir.def(d) {
                hir::Def::Fn(f) => (f.ret, f.name.starts_with(hir::METHOD_VIEW)),
                _ => super::ice("a conversion to a function type that is no function"),
            };
            // The first one of a type, as made.
            let all = hir.any_fn_views().all(o);
            let views = (all.iter().rev())
                .map(|&d| (of(d), d))
                .map(|((ret, method), d)| ((self.canon(ret), method), d))
                .collect();
            self.fn_views = Some(views);
        }
        let ty = self.canon(ty);
        let views = self.fn_views.as_ref()?;
        views.get(&(ty, method)).copied()
    }
}

impl FnLower<'_, '_> {
    /// `u as G` for a generic function value type `G`: when the `any` at `p` (descriptor
    /// `desc`) holds a generic closure made as a `G`, the interface value of its data and its
    /// own table written to `out`, then `done`; else on to the next test.
    pub(super) fn any_to_generic_fn(
        &mut self,
        p: &Place,
        ty: TyId,
        desc: Operand,
        out: &Place,
        done: vir::BlockId,
    ) {
        // Only then do functions' `any` tables have the slots read here.
        if !self.cx.is_generic_fn_value(ty) || !self.cx.boxing.generic_any.get() {
            return;
        }
        let tag = self.any_tag_of(desc.clone());
        let is_fn = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, tag, cint(TAG_FUNCTION as i128, Ty::U64)),
        );
        let (check, yes, no) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_fn, check, no);
        self.switch_to(check);
        let word = |lw: &mut Self, slot: i128, t: Ty| {
            let off = cint(8 * (slot + super::glue::vtable::HIDDEN), Ty::U64);
            let at = lw.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, desc.clone(), off));
            let pp = lw.operand_place(at, Ty::Ptr);
            Place {
                local: pp.local,
                proj: [Proj::Deref(t)].into(),
            }
        };
        let id = word(self, SLOT_GENERIC_TYPE, Ty::U64);
        let key = self.cx.number_of(super::program::Numbered::Type, ty.0);
        let same = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(id), cint(key as i128, Ty::U64)),
        );
        self.branch(same, yes, no);
        self.switch_to(yes);
        let table = word(self, SLOT_GENERIC_TABLE, Ty::Ptr);
        let table = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(table)));
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let v = self.build_agg(ty, vec![data, table]);
        let v = self.take_owned(v);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }

    /// `x as F` for the function type `ty` (module docs), or for a generator type (velt_sema
    /// `dynamic_generator.rs`): when the `any` at `p` (owned, descriptor `desc`) holds a function
    /// (a generator), what `F`'s conversion function makes of it (for a function its closure)
    /// written to `out`, then `done`; else on to the next test. The conversion function takes
    /// the `any`.
    pub(super) fn any_to_fn_view(
        &mut self,
        p: &Place,
        ty: TyId,
        desc: Operand,
        out: &Place,
        done: vir::BlockId,
    ) {
        let Some(view) = self.cx.fn_view(ty) else {
            return;
        };
        // A program whose generators are all taken as they are has no use for the conversion.
        if matches!(self.cx.kind(ty), TyKind::Adt(d, _) if self.is_generator_class(d))
            && !self.holds_other_generator(ty)
        {
            return;
        }
        let is = match self.cx.kind(ty) {
            TyKind::Adt(d, _) if self.is_generator_class(d) => {
                let any = self.cx.any_ty();
                self.instance_test(p, any, d)
            }
            _ => {
                let tag = self.any_tag_of(desc);
                let want = cint(TAG_FUNCTION as i128, Ty::U64);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want))
            }
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let arg = self.addr(p.clone());
        let v = self.call_std_hook(view, vec![], vec![arg]);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }
}
