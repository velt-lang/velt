//! What a spread literal's key order needs of a source that a later part of the literal may replace
//! (velt_sema `body/expr/held_order.rs`, #5808), read where the spread stands: the order word of
//! the object there, and which of its optional fields it has. The object itself isn't kept, and
//! where its type's objects are all alike there is nothing to read.
//!
//! An object whose type keeps keys it lacks (extra_keys.rs) is copied there where it has some, as
//! the later parts may change them (#6319).

use velt_sema::hir::{self, ExprKind as H, TyId, TyKind};
use velt_sema::key_order::{HELD_SOURCE, KEPT_SOURCE, ONLY_SOURCE};

use super::glue::Glue;
use super::hook_calls::{self as hooks, Construct};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The source the variable at `at` stands for: nothing is stored there.
pub(super) struct HeldOrder {
    at: Place,
    word: Option<vir::Local>,
    /// Whether it has each optional field, by index.
    present: Vec<(u32, vir::Local)>,
}

impl FnLower<'_, '_> {
    /// `let local = init` of such a source (`key_order::HELD_SOURCE`). `false`: `init` is none, or
    /// a class instance or an object held in place, which the variable holds as any other does.
    pub(super) fn let_held_source(&mut self, local: hir::LocalId, init: &hir::Expr) -> bool {
        if self.let_whole_source(local, init) {
            return true;
        }
        let Some(var) = self.info[local.0 as usize].vir else {
            return false;
        };
        let name = self.locals[var.0 as usize].name.as_deref();
        let stays = name == Some(KEPT_SOURCE);
        let alone = name == Some(ONLY_SOURCE);
        if !stays && !alone && name != Some(HELD_SOURCE) {
            return false;
        }
        let t = self.sub(init.ty);
        // One that may be missing, in an option.
        let (object, option) = match self.cx.kind(t) {
            TyKind::Option(held, _) => (held, true),
            _ => (t, false),
        };
        let (H::Call { args, .. }, TyKind::Adt(d, _)) = (&init.kind, self.cx.kind(object)) else {
            return false;
        };
        let [source] = args.as_slice() else {
            return false;
        };
        if self.cx.extras_slot(object).is_some() {
            // An object held in place has no other name to change its keys through.
            let by_ptr = self.cx.ty(object) == Ty::Ptr;
            // The object itself, where another may take its place: another source may have keys, and
            // then those of its type are listed among them.
            let held = !stays && !(alone && by_ptr);
            let at = match held {
                true => {
                    self.let_value(local, Some(init));
                    self.local_place(local)
                }
                false if by_ptr => self.place_expr(source),
                false => Place::local(var),
            };
            if by_ptr && !self.dead() {
                self.note_kept_now(local, &at, (object, t), source);
            }
            if held {
                return true;
            }
        }
        if stays {
            self.named_again.insert(local, source.clone());
            return true;
        }
        if option || self.cx.is_class(t) {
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

    /// The keys the object at `at`, of type `t`, keeps now that its type lacks, for the plan's source
    /// `local`: a copy of it where it has some, as a later part of the literal may change them.
    /// `held`: the type of the source, an option of `t` where it may be missing. A `source` made of
    /// a proxy's fields (spread_source.rs) is held itself: nothing else has it to change it, and it
    /// has only the fields the literal reads, so a copy of it would read empty ones.
    fn note_kept_now(
        &mut self,
        local: hir::LocalId,
        at: &Place,
        (t, held): (TyId, TyId),
        source: &hir::Expr,
    ) {
        let copy = Place::local(self.temp(Ty::Ptr));
        self.assign(copy.clone(), Rvalue::Use(cint(0, Ty::Ptr)));
        let done = self.new_block();
        if held != t {
            let there = self.non_null(Operand::Copy(at.clone()));
            self.when(there, done);
        }
        if let Some(made) = self.is_made(source) {
            let (own, other) = (self.new_block(), self.new_block());
            self.branch(made, own, other);
            self.switch_to(own);
            if let Some(some) = self.has_extras(at, t) {
                self.when(some, done);
                let now = self.share_value(Operand::Copy(at.clone()), t);
                self.assign(copy.clone(), Rvalue::Use(now));
            }
            self.goto(done);
            self.switch_to(other);
        }
        if let Some(tagged) = self.stands_for(at, t) {
            let plain = self.new_block();
            self.branch(tagged, done, plain);
            self.switch_to(plain);
        }
        if let Some(some) = self.has_extras(at, t) {
            self.when(some, done);
            let now = self.call_glue(Glue::KeptCopy, t, vec![Operand::Copy(at.clone())]);
            self.assign(copy.clone(), Rvalue::Use(now));
        }
        self.goto(done);
        self.switch_to(done);
        // Until the literal has taken its keys (extra_spread.rs `spread_made`).
        self.own_place(copy.clone(), t);
        self.kept_now.insert(local, copy);
    }

    /// The kept keys of the plan's source `local` (an index of `sources`) as they were where the
    /// spread stands: the copy that has them, null where there were none. `None` for a source that is
    /// read when the literal is built.
    pub(super) fn kept_now(&self, sources: &[hir::LocalId], local: u32) -> Option<Place> {
        self.kept_now.get(sources.get(local as usize)?).cloned()
    }

    /// `Glue::KeptCopy`: a new object of type `ty` with the fields, the key order and the keys its
    /// type lacks of the object `obj`, which has some.
    pub(super) fn kept_copy_body(&mut self, obj: vir::Local, ty: TyId) {
        self.push_scope(ScopeKind::Block);
        let from = Place::local(obj);
        let e = Place::local(self.temp(Ty::Ptr));
        let (anew, taken) = (self.new_block(), self.new_block());
        match self.share_extras(&from, ty, &e, anew) {
            Some(()) => self.goto(taken),
            None => self.goto(anew),
        }
        self.switch_to(anew);
        let made = hooks::extra_spread(self, Construct::ExtraKeys)
            .emit(self)
            .op();
        self.assign(e.clone(), Rvalue::Use(made));
        self.spread_taken(&e, (&from, ty), ty);
        self.goto(taken);
        self.switch_to(taken);
        let value = self.content(&from, ty);
        let slot = self.cx.extras_slot(ty);
        let mut ops = vec![];
        for (i, t) in self.cx.part_types(ty).into_iter().enumerate() {
            if self.cx.is_unit(t) {
                continue;
            }
            let field = self.cx.vir_field(ty, i as u32);
            ops.push(match slot == Some(field) {
                true => Operand::Copy(e.clone()),
                false => self.share_value(Operand::Copy(proj(&value, Proj::Field(field))), t),
            });
        }
        let new = self.filled_object(ty, ops);
        self.scopes.pop();
        self.terminate(Terminator::Return(new));
    }

    /// Whether the object of type `t` at `place` has its optional field `index`.
    pub(super) fn spread_has(&mut self, place: &Place, t: TyId, index: u32) -> Operand {
        let fty = self.cx.member_ty(t, index);
        let fp = self.field_place(place, t, index);
        let v = self.field_present(&fp, t, index, fty);
        self.rvalue_temp(Ty::Bool, Rvalue::Use(v))
    }

    pub(super) fn held_order(&self, place: &Place) -> Option<&HeldOrder> {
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
