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

use velt_sema::hir::{self, TyId, TyKind};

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

    /// Body of `Glue::AskLast` for type `ty`, `(value: ptr) -> bool`: marks what the value is and holds, and
    /// asks every function in it to last; whether all does. `value`: an object of exactly the class `ty`, or the
    /// address of a list, an object of an object type, or a union.
    pub(in crate::lower) fn ask_last_body(&mut self, value: vir::Local, ty: TyId) {
        let out = Place::local(self.temp(Ty::Bool));
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(no));
        let depth = self.lasting_word(AT_DEPTH);
        let was = self.atomic_call(LOAD, vec![depth.clone()]);
        let fits = Rvalue::Binary(BinOp::Lt, was.clone(), cint(DEPTH, Ty::U64));
        let fits = self.rvalue_temp(Ty::Bool, fits);
        let (yes, back, end) = (self.new_block(), self.new_block(), self.new_block());
        self.when(fits, end);
        let deeper = Rvalue::Binary(BinOp::Add, was.clone(), cint(1, Ty::U64));
        let deeper = self.rvalue_temp(Ty::U64, deeper);
        self.atomic_call(STORE, vec![depth.clone(), deeper]);
        match self.cx.is_class(ty) {
            true => self.ask_fields(value, ty, [yes, back]),
            false => {
                let at = self.deref_param(value, ty);
                self.ask_value(&at, ty, [yes, back]);
            }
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

    /// The object `object` of exactly the class `ty`: on to `yes` or `no`. The last field that holds an object of
    /// the same class is followed in a loop, so a chain of any length is walked in one frame.
    fn ask_fields(&mut self, object: vir::Local, ty: TyId, [yes, no]: [vir::BlockId; 2]) {
        let fields = self.cx.fields_of(ty).to_vec();
        let same = |cx: &mut Cx<'_>, f: TyId| match *cx.raw_kind(f) {
            TyKind::Option(x, _) => cx.canon(x) == ty && cx.traceable(ty),
            _ => false,
        };
        let next = (0..fields.len()).rev().find(|&i| same(self.cx, fields[i]));
        let head = self.new_block();
        self.goto(head);
        self.switch_to(head);
        let at = Place::local(object);
        self.itself(&at, ty, no);
        // (An object that has one owner has no count, and is met once.)
        if self.cx.counted(ty) {
            self.meet(Operand::Copy(at.clone()), ty, [yes, no]);
        }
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
                self.branch(some, more, yes);
                self.switch_to(more);
                let held = self.some_payload(&field, fields[i]);
                self.assign(at, Rvalue::Use(Operand::Copy(held)));
                self.goto(head);
            }
            None => self.goto(yes),
        }
    }

    /// The list, object or union of type `t` at `place`: on to `yes` or `no`.
    fn ask_value(&mut self, place: &Place, t: TyId, [yes, no]: [vir::BlockId; 2]) {
        let boxed = self.cx.boxed(t);
        if boxed {
            let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
            let some = self.non_null(p.clone());
            self.when(some, yes);
            self.itself(place, t, no);
            self.meet(p, t, [yes, no]);
        } else {
            self.itself(place, t, no);
        }
        let of = match *self.cx.raw_kind(t) {
            TyKind::Array(e) => Some(e),
            _ => None,
        };
        if let Some(e) = of {
            if !self.cx.counts_atomically(e, 0) {
                let list = match boxed {
                    true => {
                        let payload = self.cx.payload_ty(t);
                        proj(place, Proj::Deref(payload))
                    }
                    false => place.clone(),
                };
                let k = self.temp(Ty::U64);
                self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
                let len = Operand::Copy(proj(&list, Proj::Field(1)));
                self.count_loop(k, len, |lw, k| {
                    let at = lw.elem_place(&list, k, e);
                    lw.ask_part(&at, e, no);
                });
            }
        } else if self.is_union(t) {
            self.each_variant(place, t, false, |lw, _, parts| {
                for (at, part) in parts {
                    lw.ask_part(&at, part, no);
                }
            });
        } else {
            let fields = self.cx.fields_of(t).to_vec();
            for (i, f) in (0..).zip(fields) {
                let field = self.unguarded_field_place(place, t, i);
                self.ask_part(&field, f, no);
            }
        }
        self.goto(yes);
    }

    /// Goes to `no` where the value of type `t` at `place` is not itself what a read of it reads: a proxy or a
    /// view, which shows another object, or an object with keys its type does not have, which others may
    /// still write.
    fn itself(&mut self, place: &Place, t: TyId, no: vir::BlockId) {
        if self.cx.proxiable(t) {
            let tagged = self.proxy_tagged(Operand::Copy(place.clone()));
            self.unless(tagged, no);
        }
        let inline = match self.cx.boxed(t) {
            true => {
                let payload = self.cx.payload_ty(t);
                proj(place, Proj::Deref(payload))
            }
            false => place.clone(),
        };
        if self.cx.array_view(t) {
            let view = self.view_tagged(&inline);
            self.unless(view, no);
        } else if self.cx.tuple_view(t) {
            let (view, _) = self.tuple_view_word(&inline);
            self.unless(view, no);
        }
        if let Some(slot) = self.cx.extras_slot(t) {
            let object = match self.cx.is_class(t) {
                true => {
                    let object = self.cx.obj_agg(t);
                    proj(place, Proj::Deref(Ty::Agg(object)))
                }
                false => inline,
            };
            let keys = Operand::Copy(proj(&object, Proj::Field(slot)));
            let keys = self.rvalue_temp(Ty::Ptr, Rvalue::Use(keys));
            let some = self.non_null(keys);
            self.unless(some, no);
        }
    }

    /// To `to` if `cond`, else on.
    fn unless(&mut self, cond: Operand, to: vir::BlockId) {
        let on = self.new_block();
        self.branch(cond, to, on);
        self.switch_to(on);
    }

    fn is_union(&self, t: TyId) -> bool {
        matches!(self.cx.raw_kind(t), TyKind::Adt(d, _) if matches!(self.cx.hir.def(*d), hir::Def::Enum(_)))
    }

    /// Marks the counted object or list `p` of type `ty` and goes on; one that has a mark: to `yes` if it lasts as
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
        if self.cx.proxiable(t) {
            let tagged = self.proxy_tagged(Operand::Copy(place.clone()));
            self.unless(tagged, no);
        }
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

    /// Asks what the value of type `t` at `place` holds to last, and goes to `no` where something doesn't.
    pub(super) fn ask_part(&mut self, place: &Place, t: TyId, no: vir::BlockId) {
        let t = self.cx.canon(t);
        if self.cx.counts_atomically(t, 0) {
            return;
        }
        if self.cx.lasting_class(t) {
            return self.ask_object(place, t, no);
        }
        // In glue of its own: its values may hold others of its type.
        let union = self.is_union(t) && !self.cx.boxed(t);
        if union || self.cx.lasting_value(t) {
            let value = self.addr(place.clone());
            let ask = self.cx.func(Work::Glue(Glue::AskLast, t));
            let out = Place::local(self.temp(Ty::Bool));
            self.call(
                vir::Callee::Func(ask),
                vec![value],
                Some(out.clone()),
                false,
            );
            return self.when(Operand::Copy(out), no);
        }
        match *self.cx.raw_kind(t) {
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
                Some(parts) => {
                    self.itself(place, t, no);
                    for (i, part) in (0..).zip(parts) {
                        let field = self.unguarded_field_place(place, t, i);
                        self.ask_part(&field, part, no);
                    }
                }
                // Nothing that may last: a type a generic class is used with, or one whose values some code
                // writes.
                None => {
                    self.goto(no);
                    let after = self.new_block();
                    self.switch_to(after);
                }
            },
        }
    }
}
