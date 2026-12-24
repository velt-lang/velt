//! `void` fields (a `T` at `T = void`). They keep no value and read as the `undefined` a `void`
//! holds (#930). An `any` can still give one something else (`f.__ref = null as any`, #1411),
//! which TypeScript accepts and Node keeps: that is lost here. The program has one writable word
//! that says so, set when an `any` other than `undefined` is converted to `void`; from then on
//! reading or showing a `void` field stops with a `TypeError` instead of giving `undefined`.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::TAG_UNDEFINED;
use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Ty};

impl Cx<'_> {
    /// The word that is 1 once a `void` lost a value. Memoized under a key no content has
    /// (alignment 0).
    fn void_lost_word(&mut self) -> StaticId {
        let key = (b"void lost".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            relocs: vec![],
            mutable: Some(crate::tls::stable_id("velt.lower.void_lost")),
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }
}

impl FnLower<'_, '_> {
    /// `any` to `void` (`f.__ref = null as any`), accepted as in TypeScript: a `void` has no
    /// value to keep, so the `any` (`v`, owned) is dropped, and noted when it wasn't `undefined`.
    pub(super) fn any_to_void(&mut self, v: Operand, from: TyId) -> Operand {
        let fvt = self.cx.ty(from);
        let p = Place::local(self.copy_to_temp(v, fvt));
        let tag = self.any_tag_of(Operand::Copy(proj(&p, Proj::Field(1))));
        let undefined = cint(TAG_UNDEFINED as i128, Ty::U64);
        let other = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, undefined));
        let (lost, next) = (self.new_block(), self.new_block());
        self.branch(other, lost, next);
        self.switch_to(lost);
        let store = AtomicCall::Store {
            bits: 64,
            order: Order::Relaxed,
        };
        let word = Operand::Const(Const::Static(self.cx.void_lost_word()), Ty::Ptr);
        self.atomic_call(store, vec![word, cint(1, Ty::U64)]);
        self.goto(next);
        self.switch_to(next);
        self.drop_glue(p, from);
        self.zero_value(Ty::Unit)
    }

    /// Before the field `name` of type `ty` is read or shown: when it is `void` and the program
    /// lost what an `any` gave one (module docs), stop.
    pub(in crate::lower) fn check_void_field(&mut self, name: &str, ty: TyId) {
        if !matches!(self.cx.kind(ty), TyKind::Unit) {
            return;
        }
        let word = Operand::Const(Const::Static(self.cx.void_lost_word()), Ty::Ptr);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Relaxed,
        };
        let w = self.atomic_call(load, vec![word]);
        let lost = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, w, cint(0, Ty::U64)));
        let (stop, next) = (self.new_block(), self.new_block());
        self.branch(lost, stop, next);
        self.switch_to(stop);
        self.panic_msg(&format!(
            "TypeError: the field `{name}` is `void` here and keeps no value, so it can't be read \
             or shown through a generic or an `any` yet (#1411)"
        ));
        self.switch_to(next);
    }

    /// `e`, a statement: when it reads a `void` field, checked as above. A read of the field's
    /// `undefined` runs it as a statement first (velt_sema `void_read`).
    pub(super) fn check_void_read(&mut self, e: &hir::Expr) {
        let hir::ExprKind::Field { base, index, .. } = &e.kind else {
            return;
        };
        let (ty, of) = (self.sub(e.ty), self.sub(base.ty));
        if let (TyKind::Unit, TyKind::Adt(d, _)) = (self.cx.kind(ty), self.cx.kind(of)) {
            let name = self.cx.adt_def(d).fields[*index as usize].name.clone();
            self.check_void_field(&name, ty);
        }
    }

    /// Is the value the option at `p` (of type `ty`) holds, when it holds one, a `void`, where the
    /// option has `undefined`: `T | undefined` at `T = void`, and `T | null | undefined`, an
    /// option of a `T | null` here. `None` where it can't be.
    pub(super) fn void_in(&mut self, p: &Place, ty: TyId) -> Option<Operand> {
        let TyKind::Option(e, n) = self.cx.kind(ty) else {
            return None;
        };
        if !n.has_undefined() {
            return None;
        }
        match self.cx.kind(e) {
            TyKind::Unit => Some(Operand::Const(Const::Bool(true), Ty::Bool)),
            TyKind::Option(v, _) if matches!(self.cx.kind(v), TyKind::Unit) => {
                let inner = self.some_payload(p, ty);
                Some(self.option_is_some(&inner, e))
            }
            _ => None,
        }
    }
}
