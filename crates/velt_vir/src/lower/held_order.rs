//! What a spread literal's key order needs of a source that a later part of the literal may replace
//! (velt_sema `body/expr/held_order.rs`, #5808), read where the spread stands: the order word of
//! the object there, and which of its optional fields it has. The object itself isn't kept, and
//! where its type's objects are all alike there is nothing to read.

use velt_sema::hir::{self, ExprKind as H, TyId, TyKind};

use super::FnLower;
use crate::vir::{self, Operand, Place, Rvalue, Ty};

/// The source the variable at `at` stands for: nothing is stored there.
pub(super) struct HeldOrder {
    at: Place,
    word: Option<vir::Local>,
    /// Whether it has each optional field, by index.
    present: Vec<(u32, vir::Local)>,
}

impl FnLower<'_, '_> {
    /// `let local = init` of such a source (`key_order::HELD_SOURCE`). `false`: `init` is none, or
    /// a class instance or an object whose type keeps keys, which the variable holds as any other
    /// does.
    pub(super) fn let_held_source(&mut self, local: hir::LocalId, init: &hir::Expr) -> bool {
        let Some(var) = self.info[local.0 as usize].vir else {
            return false;
        };
        let name = self.locals[var.0 as usize].name.as_deref();
        if name != Some(velt_sema::key_order::HELD_SOURCE) {
            return false;
        }
        let t = self.sub(init.ty);
        let (H::Call { args, .. }, TyKind::Adt(d, _)) = (&init.kind, self.cx.kind(t)) else {
            return false;
        };
        let [source] = args.as_slice() else {
            return false;
        };
        // The keys an object keeps that its type lacks (extra_spread.rs) are read from it later.
        if self.cx.is_class(t) || self.cx.extras_slot(t).is_some() {
            return false;
        }
        let place = self.place_expr(source);
        if self.dead() {
            return true;
        }
        let word = self.order_place(&place, t).map(|w| {
            let l = self.temp(Ty::U64);
            self.assign(Place::local(l), Rvalue::Use(Operand::Copy(w)));
            l
        });
        let optional: Vec<u32> = (0u32..)
            .zip(&self.cx.adt_def(d).fields)
            .filter(|(_, f)| f.optional)
            .map(|(i, _)| i)
            .collect();
        let mut present = vec![];
        for i in optional {
            let has = self.spread_has(&place, t, i);
            let l = self.temp(Ty::Bool);
            self.assign(Place::local(l), Rvalue::Use(has));
            present.push((i, l));
        }
        let at = self.local_place(local);
        self.held_orders.push(HeldOrder { at, word, present });
        true
    }

    /// Whether the object of type `t` at `place` has its optional field `index`.
    pub(super) fn spread_has(&mut self, place: &Place, t: TyId, index: u32) -> Operand {
        let fty = self.cx.member_ty(t, index);
        let fp = self.field_place(place, t, index);
        let v = self.field_present(&fp, t, index, fty);
        self.rvalue_temp(Ty::Bool, Rvalue::Use(v))
    }

    fn held_order(&self, place: &Place) -> Option<&HeldOrder> {
        self.held_orders.iter().rev().find(|h| h.at == *place)
    }

    /// [`Self::spread_has`] as read where the spread stands, if `place` is such a source.
    pub(super) fn held_present(&self, place: &Place, index: u32) -> Option<Operand> {
        let held = self.held_order(place)?;
        let (_, l) = held.present.iter().find(|p| p.0 == index)?;
        Some(Operand::Copy(Place::local(*l)))
    }

    /// Where the order word of the spread source of type `t` at `place` is, as `order_place` says.
    pub(super) fn source_order(&mut self, place: &Place, t: TyId) -> Option<Place> {
        match self.held_order(place) {
            Some(held) => held.word.map(Place::local),
            None => self.order_place(place, t),
        }
    }
}
