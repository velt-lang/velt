//! Which of a program's functions a code address is, found without comparing it with each: a table
//! of the answers given before, in front of the comparisons of `Glue::ArrowCode` (fn_shapes.rs).
//! Addresses are the linker's, so nothing sorted or perfect can be made of them here.
//!
//! The table is direct-mapped: a code address has one slot, a writable word (`StaticData::mutable`)
//! holding the address and its answer packed into 64 bits, 0 where nothing is noted. A word is
//! read and written whole, relaxed: any thread sees no answer or a right one, and two threads
//! that note the same address note the same word. A slot shared by two addresses holds the last
//! one asked for. The words' addresses are a read-only table's, since a mutable static is one word.
//!
//! An address has to name one function, so the linker must never fold functions with the same code
//! (`/OPT:ICF`, `--icf=all`): two arrows that differ only in a default would answer the same. It
//! doesn't today, where Windows's objects have one `.text`; `f.name` and `f.length` rest on it too.
//!
//! Not under the JIT: a session's words outlive an edit of the program, which may give an
//! address another function or answer.

use super::{cint, FnLower};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{
    self, BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// Up to this many functions are compared one by one: about what the table costs.
const FEW: usize = 8;

/// The most slots of a table, a power of two.
const MOST_SLOTS: usize = 256;

/// The bits of a word below the address: the answer.
const ANSWER_BITS: u32 = 16;

/// 2^64 over the golden ratio (Fibonacci hashing): spreads addresses that are multiples of 16, and
/// the small table indices that are WebAssembly's.
const SPREAD: i128 = 0x9E37_79B9_7F4A_7C15;

impl FnLower<'_, '_> {
    /// In the body of a glue `(code) -> u32` that compares `code` with `count` functions: returns
    /// the answer noted for it, and goes on where there is none, with the address of its slot.
    /// `None`: no table.
    pub(super) fn code_slot(&mut self, code: vir::Local, count: usize) -> Option<Operand> {
        if count <= FEW || count >= 1 << ANSWER_BITS || self.cx.jit {
            return None;
        }
        let bits = (2 * count).next_power_of_two().min(MOST_SLOTS).ilog2();
        let table = self.code_table(1 << bits);
        let addr = self.code_address(code);
        let spread = Rvalue::Binary(BinOp::Mul, addr.clone(), cint(SPREAD, Ty::U64));
        let spread = self.rvalue_temp(Ty::U64, spread);
        let shift = cint(i128::from(64 - bits), Ty::U64);
        let k = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shr, spread, shift));
        let at = Rvalue::Binary(BinOp::Mul, k, cint(8, Ty::U64));
        let at = self.rvalue_temp(Ty::U64, at);
        let table = Operand::Const(Const::Static(table), Ty::Ptr);
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, table, at));
        let at = self.operand_place(at, Ty::Ptr);
        let slot = Operand::Copy(super::operand::proj(&at, Proj::Deref(Ty::Ptr)));
        let slot = self.rvalue_temp(Ty::Ptr, Rvalue::Use(slot));
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Relaxed,
        };
        let word = self.atomic_call(load, vec![slot.clone()]);
        let word = self.rvalue_temp(Ty::U64, Rvalue::Use(word));
        let shift = cint(i128::from(ANSWER_BITS), Ty::U64);
        let noted = Rvalue::Binary(BinOp::Shr, word.clone(), shift);
        let noted = self.rvalue_temp(Ty::U64, noted);
        let hit = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, noted, addr));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(hit, yes, no);
        self.switch_to(yes);
        let mask = cint((1 << ANSWER_BITS) - 1, Ty::U64);
        let answer = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, word, mask));
        let answer = self.cast_to(answer, Ty::U64, Ty::U32);
        self.terminate(Terminator::Return(answer));
        self.switch_to(no);
        Some(slot)
    }

    /// Returns `answer` for `code`, noted in its slot when it has one ([`Self::code_slot`]) and its
    /// address leaves the word room for the answer.
    pub(super) fn return_code(&mut self, code: vir::Local, answer: u32, slot: &Option<Operand>) {
        if let Some(slot) = slot {
            let addr = self.code_address(code);
            let shift = cint(i128::from(64 - ANSWER_BITS), Ty::U64);
            let high = Rvalue::Binary(BinOp::Shr, addr.clone(), shift);
            let high = self.rvalue_temp(Ty::U64, high);
            let fits = Rvalue::Binary(BinOp::Eq, high, cint(0, Ty::U64));
            let fits = self.rvalue_temp(Ty::Bool, fits);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(fits, yes, no);
            self.switch_to(yes);
            let shift = cint(i128::from(ANSWER_BITS), Ty::U64);
            let word = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, addr, shift));
            let answer = cint(i128::from(answer), Ty::U64);
            let word = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, word, answer));
            let store = AtomicCall::Store {
                bits: 64,
                order: Order::Relaxed,
            };
            self.atomic_call(store, vec![slot.clone(), word]);
            self.goto(no);
            self.switch_to(no);
        }
        self.terminate(Terminator::Return(cint(i128::from(answer), Ty::U32)));
    }

    fn code_address(&mut self, code: vir::Local) -> Operand {
        self.cast_to(Operand::Copy(Place::local(code)), Ty::Ptr, Ty::U64)
    }

    /// The addresses of `slots` empty words of a table's own.
    fn code_table(&mut self, slots: usize) -> StaticId {
        // (Each word's name has its number.)
        let words: Vec<StaticId> = (0..slots)
            .map(|_| {
                self.cx.statics.add_own(|id| {
                    let name = format!("velt.lower.code_cache.{}", id.0);
                    StaticData {
                        bytes: vec![0; 8],
                        align: 8,
                        mutable: Some(crate::tls::stable_id(&name)),
                        ..Default::default()
                    }
                })
            })
            .collect();
        self.cx.statics.add(StaticData {
            bytes: vec![0; 8 * slots],
            align: 8,
            relocs: (0..)
                .map(|k| 8 * k)
                .zip(words.into_iter().map(Const::Static))
                .collect(),
            ..Default::default()
        })
    }
}
