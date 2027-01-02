//! Counts of the objects that may last (module_state/lasting_class.rs): an object that a module constant
//! holds to the end of the process is marked when the constant is made. A count word with the mark is
//! never written again, so that any thread may take references to the object and give them back. Every
//! other object of such a class counts as the objects of its type do (rc.rs, rc_tracked.rs).

use velt_sema::hir::TyId;

use super::{cint, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Rvalue, Ty};

/// The mark, in the two top bits of the count word: those of the weak core (std's weak_mem.velt `RC_WEAK`
/// and `RC_GATED`), which no object of such a class has. What looks at the word takes it for more than one
/// reference, the collector for an object that is in no set and joins none (std's cycles_roots.velt
/// `add`). Tested by the sign.
const MARK: i128 = 3 << 62;
/// Below it, above two bits that make the count more than 1: the walk that marked the object.
const WALK_SHIFT: u32 = 2;
const MORE_THAN_ONE: i128 = 2;

impl FnLower<'_, '_> {
    /// Has the count word `word` the mark?
    pub(super) fn is_marked(&mut self, word: Operand) -> Operand {
        let signed = self.rvalue_temp(Ty::I64, Rvalue::Cast(word, Ty::I64));
        self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Lt, signed, cint(0, Ty::I64)),
        )
    }

    /// `then` for the (non-null) object `p` of type `ty`, but not for one that lasts.
    pub(super) fn unless_lasting(&mut self, p: &Operand, ty: TyId, then: impl FnOnce(&mut Self)) {
        if !self.cx.may_be_lasting(ty) {
            return then(self);
        }
        let word = Operand::Copy(self.count_place(p.clone()));
        let marked = self.is_marked(word);
        let (counted, join) = (self.new_block(), self.new_block());
        self.branch(marked, join, counted);
        self.switch_to(counted);
        then(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// On to `done` where the (non-null) object `p` of type `ty` lasts.
    pub(super) fn leave_lasting(&mut self, p: &Operand, ty: TyId, done: BlockId) {
        if !self.cx.counted(ty) || !self.cx.may_be_lasting(ty) {
            return;
        }
        let word = Operand::Copy(self.count_place(p.clone()));
        let marked = self.is_marked(word);
        let counted = self.new_block();
        self.branch(marked, done, counted);
        self.switch_to(counted);
    }

    /// The object `p` of type `ty`, whose references nobody counts from now on: the walk `walk` met it. Under
    /// the module lock, or before a second thread knows the object.
    pub(super) fn mark_lasting(&mut self, p: Operand, ty: TyId, walk: Operand) {
        if self.cx.tracked_class(ty) {
            self.untrack_sent(p.clone());
        }
        let by = cint(i128::from(WALK_SHIFT), Ty::U64);
        let walk = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, walk, by));
        let mark = cint(MARK | MORE_THAN_ONE, Ty::U64);
        let word = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, walk, mark));
        let at = self.count_place(p);
        self.assign(at, Rvalue::Use(word));
    }

    /// The walk that marked an object whose count word is `word`.
    pub(super) fn marked_by(&mut self, word: Operand) -> Operand {
        let low = cint((1 << 32) - 1, Ty::U64);
        let by = cint(i128::from(WALK_SHIFT), Ty::U64);
        let walk = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shr, word, by));
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, walk, low))
    }
}
