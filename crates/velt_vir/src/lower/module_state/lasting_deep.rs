//! A module constant that holds objects (a service, a chain of a table's rows, each with a page's
//! function), read without the module lock.
//!
//! When its slot has been filled, the value is walked once, under the lock: glue of each class marks the
//! object as one that lasts (rc_lasting.rs), asks the functions in its fields to last (lasting.rs) and goes on
//! into the objects it holds, down a chain in a loop. What a function captured is walked as the function is
//! asked. Nothing in such an object changes after it is made (lasting_class.rs), so the answer holds for
//! good. It is kept in a word of the slot's own, which a read looks at: set, the slot is reached without
//! the lock, else with it, as before.
//!
//! An object met again is not walked again: others share it, or it holds itself. Its mark has the slot whose
//! walk met it first. Of the walk under way, it is as good as what the walk finds. Of another one, it lasts
//! unless that one ended early: then what it holds may not. Such an object stays marked, which takes
//! nothing from it, as its constant holds it to the end all the same.
//!
//! A walk that leads too deep (a chain in another field than the last of its class) ends early.

use velt_sema::hir::{TyId, TyKind};

use super::lasting::Functions;
use super::Access;
use crate::atomic::{AtomicCall, Order};
use crate::lower::glue::vtable::SLOT_ASK_LAST;
use crate::lower::operand::proj;
use crate::lower::{cint, Cx, FnLower, Glue, Work};
use crate::vir::{
    self, BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// In a way, alone: not a field, but the whole value, of this type, walked.
pub(super) const DEEP: u32 = u32::MAX - 1;

/// How many objects one in another a walk goes into.
const DEPTH: i128 = 500;

/// Words of all walks, in `Cx::lasting_words` beside each slot's own ([`FnLower::deep_slot`]). Initializers run one at a time. The slot whose walk is under way,
const WALK: u32 = u32::MAX;
/// how deep it is,
const AT_DEPTH: u32 = u32::MAX - 1;
/// and a bit for each that ended early: its slot's number modulo 64, so that another slot of that bit may
/// keep the lock for it.
const ENDED: u32 = u32::MAX - 2;

const LOAD: AtomicCall = AtomicCall::Load {
    bits: 64,
    order: Order::Relaxed,
};
const STORE: AtomicCall = AtomicCall::Store {
    bits: 64,
    order: Order::Relaxed,
};

/// The type of the value that is walked, if `functions` say so.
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
    /// The word `of` a slot, or of all walks.
    fn lasting_word(&mut self, of: u32) -> StaticId {
        if let Some(&word) = self.lasting_words.get(&of) {
            return word;
        }
        let name = format!("velt.lower.module_state.lasting.{of}");
        let word = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            mutable: Some(crate::tls::stable_id(&name)),
            ..Default::default()
        });
        self.lasting_words.insert(of, word);
        word
    }
}

impl FnLower<'_, '_> {
    fn lasting_word(&mut self, of: u32) -> Operand {
        Operand::Const(Const::Static(self.cx.lasting_word(of)), Ty::Ptr)
    }

    /// The bit of the walk `walk` in [`ENDED`].
    fn ended_bit(&mut self, walk: Operand) -> Operand {
        let by = Rvalue::Binary(BinOp::BitAnd, walk, cint(63, Ty::U64));
        let by = self.rvalue_temp(Ty::U64, by);
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, cint(1, Ty::U64), by))
    }

    /// The place of slot `slot`, whose value is walked: reached with the lock unless all in it was found
    /// to last. Then its word has the address of the block, so that one load says that the slot is
    /// initialized, that it lasts and where it is.
    pub(super) fn deep_slot(&mut self, slot: u32) -> Place {
        self.cx.module_desc();
        self.cx.note_slot(slot);
        let word = self.lasting_word(slot);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Acquire,
        };
        let said = self.atomic_call(load, vec![word]);
        let lasts = Rvalue::Binary(BinOp::Ne, said.clone(), cint(0, Ty::U64));
        let lasts = self.rvalue_temp(Ty::Bool, lasts);
        let block = Place::local(self.temp(Ty::Ptr));
        let (found, lock, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(lasts, found, lock);
        self.switch_to(found);
        self.assign(block.clone(), Rvalue::Cast(said, Ty::Ptr));
        self.goto(done);
        self.switch_to(lock);
        let state = self.cx.func(Work::ModuleAccess(Access::State));
        let args = vec![cint(slot.into(), Ty::U64)];
        self.call(vir::Callee::Func(state), args, Some(block.clone()), false);
        self.goto(done);
        self.switch_to(done);
        self.slot_in(Operand::Copy(block), slot)
    }

    /// The walk of slot `slot` starts, where constants may hold objects at all.
    pub(super) fn walk_starts(&mut self, slot: u32) {
        if self.cx.objects_last() {
            let walk = self.lasting_word(WALK);
            self.atomic_call(STORE, vec![walk, cint(slot.into(), Ty::U64)]);
        }
    }

    /// The walk of slot `slot`, whose value is walked as a whole, has found that all lasts.
    pub(super) fn walk_found(&mut self, slot: u32, block: vir::Local) {
        let word = self.lasting_word(slot);
        let store = AtomicCall::Store {
            bits: 64,
            order: Order::Release,
        };
        let block = Rvalue::Cast(Operand::Copy(Place::local(block)), Ty::U64);
        let block = self.rvalue_temp(Ty::U64, block);
        self.atomic_call(store, vec![word, block]);
    }

    /// The walk of slot `slot` ended early.
    pub(super) fn walk_ended(&mut self, slot: u32) {
        if self.cx.objects_last() {
            let ended = self.lasting_word(ENDED);
            let was = self.atomic_call(LOAD, vec![ended.clone()]);
            let bit = self.ended_bit(cint(slot.into(), Ty::U64));
            let now = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, was, bit));
            self.atomic_call(STORE, vec![ended, now]);
        }
    }

    /// Body of `Glue::AskLast` for class `ty`, `(object: ptr) -> bool`: marks the object, which is of
    /// exactly this class, and the objects it holds, and asks every function in them to last; whether all do.
    /// The last field that holds an object of the same class is followed in a loop, so a chain of any
    /// length is walked in one frame.
    pub(in crate::lower) fn ask_last_body(&mut self, object: vir::Local, ty: TyId) {
        let fields = self.cx.fields_of(ty).to_vec();
        let same = |cx: &mut Cx<'_>, f: TyId| match *cx.raw_kind(f) {
            TyKind::Option(x, _) => cx.canon(x) == ty && cx.traceable(ty),
            _ => false,
        };
        let next = (0..fields.len()).rev().find(|&i| same(self.cx, fields[i]));
        let out = Place::local(self.temp(Ty::Bool));
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(no));
        let depth = self.lasting_word(AT_DEPTH);
        let was = self.atomic_call(LOAD, vec![depth.clone()]);
        let fits = Rvalue::Binary(BinOp::Lt, was.clone(), cint(DEPTH, Ty::U64));
        let fits = self.rvalue_temp(Ty::Bool, fits);
        let (end, back) = (self.new_block(), self.new_block());
        self.when(fits, end);
        let deeper = Rvalue::Binary(BinOp::Add, was.clone(), cint(1, Ty::U64));
        let deeper = self.rvalue_temp(Ty::U64, deeper);
        self.atomic_call(STORE, vec![depth.clone(), deeper]);
        let (head, yes) = (self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let at = Place::local(object);
        // (An object that has one owner has no count, and is met once.)
        if self.cx.counted(ty) {
            self.meet(Operand::Copy(at.clone()), ty, [yes, back]);
        }
        for (i, &f) in fields.iter().enumerate() {
            if Some(i) == next {
                continue;
            }
            let field = self.unguarded_field_place(&at, ty, i as u32);
            self.ask_part(&field, f, back);
        }
        match next {
            Some(i) => {
                let field = self.unguarded_field_place(&at, ty, i as u32);
                let some = self.option_is_some(&field, fields[i]);
                let more = self.new_block();
                self.branch(some, more, yes);
                self.switch_to(more);
                let held = self.some_payload(&field, fields[i]);
                self.assign(at, Rvalue::Use(Operand::Copy(held)));
                self.goto(head);
            }
            None => self.goto(yes),
        }
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(Self::ctrue()));
        self.goto(back);
        self.switch_to(back);
        self.atomic_call(STORE, vec![depth, was]);
        self.goto(end);
        self.switch_to(end);
        self.terminate(Terminator::Return(Operand::Copy(out)));
    }

    /// Marks the counted object `p` of class `ty` and goes on; one that has a mark: to `yes` if it lasts as
    /// far as is known (module docs), else to `no`.
    fn meet(&mut self, p: Operand, ty: TyId, [yes, no]: [vir::BlockId; 2]) {
        let word = Operand::Copy(self.count_place(p.clone()));
        let word = self.rvalue_temp(Ty::U64, Rvalue::Use(word));
        let walk = self.lasting_word(WALK);
        let walk = self.atomic_call(LOAD, vec![walk]);
        let marked = self.is_marked(word.clone());
        let (again, new, other) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(marked, again, new);
        self.switch_to(again);
        let by = self.marked_by(word);
        let own = Rvalue::Binary(BinOp::Eq, by.clone(), walk.clone());
        let own = self.rvalue_temp(Ty::Bool, own);
        self.branch(own, yes, other);
        self.switch_to(other);
        let bit = self.ended_bit(by);
        let ended = self.lasting_word(ENDED);
        let ended = self.atomic_call(LOAD, vec![ended]);
        let ended = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, ended, bit));
        let whole = Rvalue::Binary(BinOp::Eq, ended, cint(0, Ty::U64));
        let whole = self.rvalue_temp(Ty::Bool, whole);
        self.branch(whole, yes, no);
        self.switch_to(new);
        self.mark_lasting(p, ty, walk);
    }

    /// Walks the object of class type `t` that `place` holds; goes to `no` where something in it doesn't
    /// last. One of a class that others extend is walked as its own class's, which its table tells.
    fn ask_object(&mut self, place: &Place, t: TyId, no: vir::BlockId) {
        let object = Operand::Copy(place.clone());
        let last = match self.cx.traceable(t) {
            true => {
                let ask = self.cx.func(Work::Glue(Glue::AskLast, t));
                let out = Place::local(self.temp(Ty::Bool));
                self.call(
                    vir::Callee::Func(ask),
                    vec![object],
                    Some(out.clone()),
                    false,
                );
                Operand::Copy(out)
            }
            false => {
                let table = self.obj_vtable(object.clone(), t);
                let ask = self.dispatch_class_glue(table, SLOT_ASK_LAST, t);
                self.call_entry(ask, vec![object], vec![Ty::Ptr], Ty::Bool)
            }
        };
        self.when(last, no);
    }

    /// Marks the list of type `t`, of elements `e`, at `place`, and walks its elements; goes to `no` where one
    /// doesn't last.
    fn ask_list(&mut self, place: &Place, (t, e): (TyId, TyId), no: vir::BlockId) {
        let done = self.new_block();
        let list = match self.cx.boxed(t) {
            true => {
                let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
                let some = self.non_null(p.clone());
                self.when(some, done);
                self.meet(p.clone(), t, [done, no]);
                let payload = self.cx.payload_ty(t);
                proj(&self.operand_place(p, Ty::Ptr), Proj::Deref(payload))
            }
            // It has one owner, and lies there.
            false => place.clone(),
        };
        if !self.cx.counts_atomically(e, 0) {
            let k = self.temp(Ty::U64);
            self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
            let len = Operand::Copy(proj(&list, Proj::Field(1)));
            self.count_loop(k, len, |lw, k| {
                let at = lw.elem_place(&list, k, e);
                lw.ask_part(&at, e, no);
            });
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// Asks what the value of type `t` at `place` holds to last, and goes to `no` where something doesn't.
    pub(super) fn ask_part(&mut self, place: &Place, t: TyId, no: vir::BlockId) {
        let t = self.cx.canon(t);
        if self.cx.counts_atomically(t, 0) {
            return;
        }
        if self.cx.lasting_class(t) {
            return self.ask_object(place, t, no);
        }
        let list = self.cx.lasting_list(t);
        match *self.cx.raw_kind(t) {
            TyKind::Array(e) if list => self.ask_list(place, (t, e), no),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                let last = self.ask_to_last(place);
                self.when(last, no);
            }
            TyKind::Option(x, _) => {
                let some = self.option_is_some(place, t);
                let (there, after) = (self.new_block(), self.new_block());
                self.branch(some, there, after);
                self.switch_to(there);
                let held = self.some_payload(place, t);
                self.ask_part(&held, x, no);
                self.goto(after);
                self.switch_to(after);
            }
            _ => match self.cx.value_parts(t) {
                Some(parts) => (0..).zip(parts).for_each(|(i, part)| {
                    let field = self.unguarded_field_place(place, t, i);
                    self.ask_part(&field, part, no);
                }),
                // Nothing that may last (`Cx::lasting_parts` says so before).
                None => {
                    self.goto(no);
                    let after = self.new_block();
                    self.switch_to(after);
                }
            },
        }
    }
}
