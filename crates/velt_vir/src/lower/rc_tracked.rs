//! Reference counts of the objects the cycle collector tracks (boxing/cycles.rs `tracked_class`,
//! docs/internals/design/cycles.md): their count word also has the number of their slot in their
//! owner's tracked set. The other counted objects are in rc.rs.

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, FnLower, LkMode};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{BinOp, Const, Operand, Proj, Rvalue, Ty};
use velt_sema::hir::{TyId, TyKind};

/// A tracked object's count word has its count in the low bits, and above them the number of its
/// slot in its owner's tracked set, 0 in none (std's cycles_slots.velt), 28 bits. One mark may be
/// above those: `RC_WEAK`, the sign bit, of an object `WeakRef`s or `weak` references refer to.
const SLOT_SHIFT: u32 = 34;
pub(super) const TRACKED_COUNT: i128 = (1 << SLOT_SHIFT) - 1;
/// The bits of the slot's number.
pub(super) const NUMBER: i128 = super::rc::LOCAL - 1 - TRACKED_COUNT;
/// `RC_WEAK` (std's weak_mem.velt).
const WEAK: i128 = 1 << 63;
/// A slot's bytes, as a shift.
const SLOT_BYTES: i128 = 4;
/// The low bits of a slot's number that are its index in its segment.
const SEGMENT_BITS: u32 = 15;

impl FnLower<'_, '_> {
    /// The count in the count word `c` of a tracked object, without its slot's number.
    fn tracked_count(&mut self, c: Operand) -> Operand {
        let k = Rvalue::Binary(BinOp::BitAnd, c, cint(TRACKED_COUNT, Ty::U64));
        self.rvalue_temp(Ty::U64, k)
    }

    /// Whether the count in the count word `c` of a tracked object is 0: asked of the word less 1
    /// (a count is never 0), which is one shift where a comparison with 1 needs the mask first.
    fn tracked_zero(&mut self, c: Operand) -> Operand {
        let k = self.tracked_count(c);
        let zero = Rvalue::Binary(BinOp::Eq, k, cint(0, Ty::U64));
        self.rvalue_temp(Ty::Bool, zero)
    }

    /// Whether the count word `c` is of a tracked object with one reference, and with no weak ones
    /// where `weak` says that they may refer to it.
    pub(super) fn tracked_unique(&mut self, c: Operand, weak: bool) -> Operand {
        let less = Rvalue::Binary(BinOp::Sub, c, cint(1, Ty::U64));
        let less = self.rvalue_temp(Ty::U64, less);
        if !weak {
            return self.tracked_zero(less);
        }
        let k = Rvalue::Binary(BinOp::BitAnd, less, cint(TRACKED_COUNT | WEAK, Ty::U64));
        let k = self.rvalue_temp(Ty::U64, k);
        let zero = Rvalue::Binary(BinOp::Eq, k, cint(0, Ty::U64));
        self.rvalue_temp(Ty::Bool, zero)
    }

    /// The release of a tracked cycle-capable object (#3119) of class `ty`: a
    /// count of 1 is the last reference (`last`); any other is decremented, and an object in no
    /// tracked set (no slot number in its count word: never released while shared, or sent from
    /// another task) joins the running task's (std's `cycleAdopt`, cold). `weak`: weak references
    /// may refer to it, which the last reference clears first.
    pub(super) fn release_tracked(
        &mut self,
        p: Operand,
        ty: TyId,
        weak: bool,
        last: impl FnOnce(&mut Self),
    ) {
        let c = self.count_place(p.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let m = Rvalue::Binary(BinOp::Sub, n.clone(), cint(1, Ty::U64));
        let m = self.rvalue_temp(Ty::U64, m);
        let one = self.tracked_zero(m.clone());
        let (last_bb, dec_bb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(one, last_bb, dec_bb);
        self.switch_to(dec_bb);
        self.assign(c, Rvalue::Use(m));
        self.join_set(p.clone(), ty, n, weak);
        self.goto(join);
        self.switch_to(last_bb);
        if weak {
            self.weak_gone(p);
        }
        last(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// The variable cell `cell`, whose value is of type `ty`, is about to be released. Where that leaves
    /// it to a closure, a tracked object in it joins the running task's set as if it were released
    /// itself: the variable may have been the only holder outside a cycle through that closure
    /// (`const a = new A(() => a.n)`), and then nothing else of the cycle is released while shared.
    pub(super) fn held_by_cell(&mut self, cell: Operand, ty: TyId) {
        let class = match self.cx.kind(ty) {
            TyKind::Option(e, _) => e,
            _ => ty,
        };
        if self.dead() || self.cx.ty(ty) != Ty::Ptr || !self.cx.tracked_class(class) {
            return;
        }
        if self.cx.lock_counted(class) {
            // A reader's variable may hold an object of the lock, which it didn't count.
            return match self.mode {
                LkMode::Deferred => {}
                _ => self.lk_split(|lw| lw.held_by_cell_outside(cell, class), |_| {}),
            };
        }
        self.held_by_cell_outside(cell, class);
    }

    /// [`Self::held_by_cell`] outside read mode, of an object of the tracked class `class`.
    fn held_by_cell_outside(&mut self, cell: Operand, class: TyId) {
        // Elsewhere the closure's end releases the object as any holder's does.
        let Some(only_cells) = self.cx.cells_hold(class) else {
            return;
        };
        let count = Operand::Copy(self.count_place(cell.clone()));
        let shared = Rvalue::Binary(BinOp::Ne, count, cint(1, Ty::U64));
        let shared = self.rvalue_temp(Ty::Bool, shared);
        let done = self.new_block();
        self.when(shared, done);
        let at = self.operand_place(cell, Ty::Ptr);
        let held = Operand::Copy(proj(&at, Proj::Deref(Ty::Ptr)));
        let held = self.rvalue_temp(Ty::Ptr, Rvalue::Use(held));
        // Nothing yet, or `null`.
        let some = self.non_null(held.clone());
        self.when(some, done);
        let word = Operand::Copy(self.count_place(held.clone()));
        let word = self.rvalue_temp(Ty::U64, Rvalue::Use(word));
        let weak = self.cx.weak_capable(class);
        if only_cells {
            // With another holder it is reachable, until that one releases it.
            let word = match weak {
                true => self.without_weak(word.clone()),
                false => word.clone(),
            };
            let alone = Rvalue::Binary(BinOp::Eq, word, cint(1, Ty::U64));
            let alone = self.rvalue_temp(Ty::Bool, alone);
            self.when(alone, done);
        }
        self.join_set(held, class, word, weak);
        self.goto(done);
        self.switch_to(done);
    }

    /// The tracked object `p` of class `ty`, whose count word was `n`, joins the running task's set if
    /// it is in none.
    pub(super) fn join_set(&mut self, p: Operand, ty: TyId, n: Operand, weak: bool) {
        let n = match weak {
            true => self.without_weak(n),
            false => n,
        };
        let none = match self.cx.lock_counted(ty) {
            // A reader's mark may be left above the number (rc.rs `LOCAL`), on a copy made of what it gave.
            true => {
                let number = Rvalue::Binary(BinOp::BitAnd, n, cint(NUMBER, Ty::U64));
                let number = self.rvalue_temp(Ty::U64, number);
                Rvalue::Binary(BinOp::Eq, number, cint(0, Ty::U64))
            }
            false => Rvalue::Binary(BinOp::Le, n, cint(TRACKED_COUNT, Ty::U64)),
        };
        let none = self.rvalue_temp(Ty::Bool, none);
        let done = self.new_block();
        self.when(none, done);
        let desc = self.cycle_desc_of(p.clone(), ty);
        let obj = ty::USize::arg(self.as_usize(p));
        let desc = ty::USize::arg(self.as_usize(desc));
        hooks::cycle_adopt(self, Construct::Cycles, obj, desc).emit(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// The count word `word` without `RC_WEAK`.
    fn without_weak(&mut self, word: Operand) -> Operand {
        let k = Rvalue::Binary(BinOp::BitAnd, word, cint(WEAK - 1, Ty::U64));
        self.rvalue_temp(Ty::U64, k)
    }

    /// The tracked object `p` is about to be freed: the weak references to it, if any (`RC_WEAK`,
    /// the sign bit), read `undefined` or `null` from now on (std's `weakGone`, cold).
    pub(super) fn weak_gone(&mut self, p: Operand) {
        let c = Operand::Copy(self.count_place(p.clone()));
        let c = self.rvalue_temp(Ty::I64, Rvalue::Cast(c, Ty::I64));
        let held = Rvalue::Binary(BinOp::Lt, c, cint(0, Ty::I64));
        let held = self.rvalue_temp(Ty::Bool, held);
        let done = self.new_block();
        self.when(held, done);
        let obj = ty::USize::arg(self.as_usize(p));
        hooks::weak_gone(self, Construct::Weak, obj).emit(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// The tracked object `p` leaves its set, if it is in one: its slot's object word is
    /// emptied (std's cycles_roots.velt `leave`), with no call and no lookup of its owner. It is
    /// about to be freed, so its count word keeps the slot's number. `marked`: the word may have a
    /// reader's mark above the number (rc.rs `LOCAL`), of an object in no set.
    pub(super) fn untrack(&mut self, p: Operand, marked: bool) {
        let at = self.count_place(p);
        let word = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(at)));
        let tracked = match marked {
            true => {
                let number = Rvalue::Binary(BinOp::BitAnd, word.clone(), cint(NUMBER, Ty::U64));
                let number = self.rvalue_temp(Ty::U64, number);
                Rvalue::Binary(BinOp::Ne, number, cint(0, Ty::U64))
            }
            false => Rvalue::Binary(BinOp::Gt, word.clone(), cint(TRACKED_COUNT, Ty::U64)),
        };
        let tracked = self.rvalue_temp(Ty::Bool, tracked);
        let done = self.new_block();
        self.when(tracked, done);
        // A reader's own may be in the set of its `read`, its mark above the number.
        let word = match marked {
            true => self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, word, cint(super::rc::LOCAL - 1, Ty::U64)),
            ),
            false => word,
        };
        let slot = self.tracked_slot(word);
        // The slot's first word, its object (`S_OBJ`).
        let slot = self.operand_place(slot, Ty::Ptr);
        self.assign(
            proj(&slot, Proj::Deref(Ty::U64)),
            Rvalue::Use(cint(0, Ty::U64)),
        );
        self.goto(done);
        self.switch_to(done);
    }

    /// The tracked object `p` is sent to another task: out of its set, if it is in one, and its count
    /// word without the slot's number (std's `cycleUntrack`, cold: a call here keeps the code small
    /// that every class a closure captures has). It has no `RC_WEAK`: one that weak references refer
    /// to is copied.
    pub(super) fn untrack_sent(&mut self, p: Operand) {
        let word = Operand::Copy(self.count_place(p.clone()));
        let tracked = Rvalue::Binary(BinOp::Gt, word, cint(TRACKED_COUNT, Ty::U64));
        let tracked = self.rvalue_temp(Ty::Bool, tracked);
        let done = self.new_block();
        self.when(tracked, done);
        let obj = ty::USize::arg(self.as_usize(p));
        hooks::cycle_untrack(self, Construct::Cycles, obj).emit(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// The slot whose number is in the count word `word`: std's cycles_slots.velt `slotAt`. Its
    /// upper bits are its segment's index in the table at the program's `Cx::cycle_slots_word`,
    /// which std sets before it hands out a number (a larger table is a copy); the lower ones are
    /// its index in the segment.
    fn tracked_slot(&mut self, word: Operand) -> Operand {
        let op = |lw: &mut Self, op, a, b| {
            let r = Rvalue::Binary(op, a, cint(b, Ty::U64));
            lw.rvalue_temp(Ty::U64, r)
        };
        let k = i128::from(SLOT_SHIFT + SEGMENT_BITS);
        let k = op(self, BinOp::Shr, word.clone(), k);
        let k = op(self, BinOp::Shl, k, 3);
        let at = op(self, BinOp::Shr, word, i128::from(SLOT_SHIFT) - SLOT_BYTES);
        let in_segment = ((1 << SEGMENT_BITS) - 1) << SLOT_BYTES;
        let at = op(self, BinOp::BitAnd, at, in_segment);
        let table = Operand::Const(Const::Static(self.cx.cycle_slots_word()), Ty::Ptr);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Relaxed,
        };
        let table = self.atomic_call(load, vec![table]);
        let seg = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, table, k));
        let seg = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(seg, Ty::Ptr));
        let seg = self.operand_place(seg, Ty::Ptr);
        let seg = Rvalue::Use(Operand::Copy(proj(&seg, Proj::Deref(Ty::U64))));
        let seg = self.rvalue_temp(Ty::U64, seg);
        let slot = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, seg, at));
        self.rvalue_temp(Ty::Ptr, Rvalue::Cast(slot, Ty::Ptr))
    }
}
