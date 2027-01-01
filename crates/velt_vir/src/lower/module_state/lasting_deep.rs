//! A module constant whose object holds others of its kind with functions in them (a chain of a
//! table's rows, each with a page's function), read without the module lock.
//!
//! The ways of lasting.rs name each function in a value by the fields that lead to it, which a value
//! that holds its own kind has no end of. Such a value is walked once instead, when its slot has been
//! filled: glue of each class asks the functions in an object's fields to last and goes on into the
//! objects it holds, down a chain in a loop. Whether all of them last is kept in a word of the slot's
//! own, which a read looks at: set, the slot is reached without the lock, else with it, as before.
//! Nothing in such an object changes after it is made (atomic_class.rs), so the answer holds for good.
//! An object that several others hold is walked for each of them, which may be without end (`t = new
//! Tree(t, t)` a hundred times): a walk looks at [`LOOKS`] objects, and where there are more the slot
//! keeps the lock. What a function captured is walked the same way, when the function is asked.

use velt_sema::hir::{TyId, TyKind};

use super::lasting::Functions;
use super::Access;
use crate::atomic::{AtomicCall, Order};
use crate::lower::{cint, Cx, FnLower, Glue, Work};
use crate::vir::{
    self, BinOp, Const, Operand, Place, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// In a way, alone: not a field, but the whole value, of this type, asked by its glue.
pub(super) const DEEP: u32 = u32::MAX - 1;

/// How many objects one walk looks at: about a millisecond.
const LOOKS: i128 = 1 << 18;

/// In `Cx::lasting_words`, beside the slots: how many objects the walk may still look at. Initializers
/// run one at a time, so there is one walk.
const LEFT: u32 = u32::MAX;

/// The type of the value that is asked as a whole, if `functions` say so.
pub(super) fn deep_of(functions: &Functions) -> Option<TyId> {
    match &functions[..] {
        [way] => match way[..] {
            [(t, DEEP)] => Some(t),
            _ => None,
        },
        _ => None,
    }
}

impl Cx<'_> {
    /// Can the glue ask every function in a value of type `t`: is each object in it of a class nothing
    /// extends, or of one whose family holds no function?
    pub(super) fn deep_askable(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        let t = self.canon(t);
        let whole = self.whole_object(t);
        match *self.raw_kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            TyKind::Option(x, _) => self.deep_askable(x, seen),
            _ if whole => {
                if seen.contains(&t) {
                    return true;
                }
                seen.push(t);
                let parts = self.fields_of(t).to_vec();
                parts.into_iter().all(|p| self.deep_askable(p, seen))
            }
            _ => self.counts_atomically(t, 0),
        }
    }

    /// The word that says whether every function in slot `slot`'s value lasts: 0 until it is known to.
    fn lasting_word(&mut self, slot: u32) -> StaticId {
        if let Some(&word) = self.lasting_words.get(&slot) {
            return word;
        }
        let name = format!("velt.lower.module_state.lasting.{slot}");
        let word = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            mutable: Some(crate::tls::stable_id(&name)),
            ..Default::default()
        });
        self.lasting_words.insert(slot, word);
        word
    }
}

impl FnLower<'_, '_> {
    fn lasting_word_at(&mut self, slot: u32) -> Operand {
        Operand::Const(Const::Static(self.cx.lasting_word(slot)), Ty::Ptr)
    }

    /// The place of slot `slot`, whose value is asked as a whole: reached with the lock unless all its
    /// functions were found to last.
    pub(super) fn deep_slot(&mut self, slot: u32) -> Place {
        self.cx.module_desc();
        self.cx.note_slot(slot);
        let block = Place::local(self.temp(Ty::Ptr));
        let args = || vec![cint(slot.into(), Ty::U64)];
        let fixed = self.cx.func(Work::ModuleAccess(Access::Fixed));
        self.call(vir::Callee::Func(fixed), args(), Some(block.clone()), false);
        let at = self.slot_in(Operand::Copy(block.clone()), slot);
        let word = self.lasting_word_at(slot);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Acquire,
        };
        let said = self.atomic_call(load, vec![word]);
        let lasts = Rvalue::Binary(BinOp::Ne, said, cint(0, Ty::U64));
        let lasts = self.rvalue_temp(Ty::Bool, lasts);
        let (lock, done) = (self.new_block(), self.new_block());
        self.branch(lasts, done, lock);
        self.switch_to(lock);
        let state = self.cx.func(Work::ModuleAccess(Access::State));
        self.call(vir::Callee::Func(state), args(), Some(block), false);
        self.goto(done);
        self.switch_to(done);
        at
    }

    /// Slot `slot`, at `at`, has been filled with an object of class type `t`: its functions are asked
    /// to last, and the slot's word says whether all do.
    pub(super) fn make_deep_last(&mut self, slot: u32, at: &Place, t: TyId) {
        self.may_look();
        let all = self.ask_object(at, t);
        let done = self.new_block();
        self.when(all, done);
        let word = self.lasting_word_at(slot);
        let store = AtomicCall::Store {
            bits: 64,
            order: Order::Release,
        };
        self.atomic_call(store, vec![word, cint(1, Ty::U64)]);
        self.goto(done);
        self.switch_to(done);
    }

    /// A walk starts: it may look at [`LOOKS`] objects.
    pub(super) fn may_look(&mut self) {
        let store = AtomicCall::Store {
            bits: 64,
            order: Order::Relaxed,
        };
        let left = self.lasting_word_at(LEFT);
        self.atomic_call(store, vec![left, cint(LOOKS, Ty::U64)]);
    }

    /// The walk looks at one more object, or goes to `no` where it has looked at as many as it may.
    fn look(&mut self, no: vir::BlockId) {
        let (bits, order) = (64, Order::Relaxed);
        let left = self.lasting_word_at(LEFT);
        let now = self.atomic_call(AtomicCall::Load { bits, order }, vec![left.clone()]);
        let some = Rvalue::Binary(BinOp::Ne, now.clone(), cint(0, Ty::U64));
        let some = self.rvalue_temp(Ty::Bool, some);
        self.when(some, no);
        let less = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, now, cint(1, Ty::U64)));
        self.atomic_call(AtomicCall::Store { bits, order }, vec![left, less]);
    }

    /// Body of `Glue::AskLast` for class `ty`, `(object: ptr) -> bool`: asks every function in the
    /// object and in the objects it holds to last; whether all do. The last field that holds an object
    /// of the same class is followed in a loop, so a chain of any length is walked in one frame.
    pub(in crate::lower) fn ask_last_body(&mut self, object: vir::Local, ty: TyId) {
        let fields = self.cx.fields_of(ty).to_vec();
        let same = |cx: &mut Cx<'_>, f: TyId| match *cx.raw_kind(f) {
            TyKind::Option(x, _) => cx.canon(x) == ty,
            _ => false,
        };
        let next = (0..fields.len()).rev().find(|&i| same(self.cx, fields[i]));
        let (head, no, done) = (self.new_block(), self.new_block(), self.new_block());
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(Self::ctrue()));
        self.goto(head);
        self.switch_to(head);
        self.look(no);
        let at = Place::local(object);
        for (i, &f) in fields.iter().enumerate() {
            if Some(i) == next {
                continue;
            }
            let field = self.unguarded_field_place(&at, ty, i as u32);
            self.ask_part(&field, f, no);
        }
        match next {
            Some(i) => {
                let field = self.unguarded_field_place(&at, ty, i as u32);
                let some = self.option_is_some(&field, fields[i]);
                let more = self.new_block();
                self.branch(some, more, done);
                self.switch_to(more);
                let held = self.some_payload(&field, fields[i]);
                self.assign(at, Rvalue::Use(Operand::Copy(held)));
                self.goto(head);
            }
            None => self.goto(done),
        }
        self.switch_to(no);
        self.assign(
            out.clone(),
            Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
        );
        self.goto(done);
        self.switch_to(done);
        self.terminate(Terminator::Return(Operand::Copy(out)));
    }

    /// Asks the object of class type `t` that `place` holds; whether all in it lasts.
    fn ask_object(&mut self, place: &Place, t: TyId) -> Operand {
        let ask = self.cx.func(Work::Glue(Glue::AskLast, t));
        let out = Place::local(self.temp(Ty::Bool));
        let object = vec![Operand::Copy(place.clone())];
        self.call(vir::Callee::Func(ask), object, Some(out.clone()), false);
        Operand::Copy(out)
    }

    /// Asks what the value of type `t` at `place` holds to last, and goes to `no` where something doesn't.
    pub(super) fn ask_part(&mut self, place: &Place, t: TyId, no: vir::BlockId) {
        let t = self.cx.canon(t);
        let whole = self.cx.whole_object(t);
        match *self.cx.raw_kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                let last = self.ask_to_last(place);
                self.when(last, no);
            }
            TyKind::Option(x, _) => {
                let x = self.cx.canon(x);
                let asked = matches!(
                    self.cx.raw_kind(x),
                    TyKind::FnPtr { .. } | TyKind::Closure(_)
                ) || self.cx.whole_object(x);
                if !asked {
                    return;
                }
                let some = self.option_is_some(place, t);
                let (there, after) = (self.new_block(), self.new_block());
                self.branch(some, there, after);
                self.switch_to(there);
                let held = self.some_payload(place, t);
                self.ask_part(&held, x, no);
                self.goto(after);
                self.switch_to(after);
            }
            _ if whole => {
                let all = self.ask_object(place, t);
                self.when(all, no);
            }
            _ => {}
        }
    }
}
