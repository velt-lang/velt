//! Reference counts of counted objects (docs/internals/design/semantics.md "Operations"): a
//! counted object is a heap block `[count: u64][payload]` whose value is the address of the
//! payload, so a pointer to it is exactly what the borrow ABI passes for an inline value. The
//! count is plain (non-atomic): counted objects never cross threads (semantics.md "Threads"), but
//! for those that a module constant holds for every task, whose word nobody writes any more
//! (rc_lasting.rs; the `_of` variants, given the object's type).
//! Inline code only — no runtime calls on the hot paths — except for the lock set
//! (boxing/locks.rs), whose objects readers of an `RwLock` share: their count operations go
//! through read_mode.velt's `lk*` hooks, which leave the shared ones alone in a `read` callback (the `_of`
//! variants, given the object's type). Those of the cycle collector's objects are in rc_tracked.rs.

use super::boxing::ShareKind;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::rt::Rt;
use super::rw_calls::LockCall;
use super::{cfunc, cint, ice, FnLower, Glue, LkMode, Work};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};
use velt_sema::hir::TyId;

/// Size of the count word in front of a counted object (also the block alignment).
const COUNT: i128 = 8;

/// How many bytes a counted object's block has in front of a payload aligned to `align`: the
/// count word, or for a payload aligned beyond it (an `@align(n)` struct) that alignment, so the
/// payload starts at a multiple of it with the count in the word just before. The block is
/// aligned to the same.
fn counted_header(align: u32) -> i128 {
    COUNT.max(i128::from(align))
}

impl super::Cx<'_> {
    /// The counted block of a `layout` value: its bytes, the header with them, and the header, which
    /// is its alignment too (std frees a collected object's block by them, cycles_collect.velt).
    pub(super) fn counted_block(&mut self, layout: Ty) -> (u32, u32) {
        let (size, align) = self.size_align(layout);
        let header = counted_header(align) as u32;
        (size + header, header)
    }
}

/// The `LOCAL` bit of a lock-set object's count word (std's read_mode.velt), and its count
/// without it.
pub(super) const LOCAL: i128 = 1 << 62;
/// The `STORED` bit (std's read_mode.velt): a reader's object stored outside every read.
pub(super) const STORED: i128 = 1 << 61;
const COUNT_MASK: i128 = LOCAL - 1;

impl FnLower<'_, '_> {
    /// `isUnique(x)` (hir `Intrinsic::IsUnique`): whether `x`, a class instance, array or boxed
    /// object, is reached by no other reference. Its whole count word is compared with 1, so an
    /// object with a flag in it (a lock-set object's `LOCAL` or `STORED`, the cycle collector's
    /// `BUFFERED`, an immortal count) is never taken as unique: copy-on-write then copies, which
    /// is always safe. A reference type the program never counts has one owner per value, so
    /// true; a lock-set type, whose count readers of an `RwLock` share, false; any other kind of
    /// value (`shared<T>`, strings, functions, interface values, plain values), false.
    ///
    /// `x` is read in place, never through a share of it (which would count it twice): a place
    /// is read as it is, and `o.f!` (sema's `match o.f { Some(b) => b, _ => panic }`) reads the
    /// option's payload in place, a null being not unique.
    pub(super) fn is_unique(&mut self, x: &velt_sema::hir::Expr) -> Operand {
        let no = || Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        let t = self.sub(x.ty);
        let kind = self.cx.share_kind(t);
        let counted = kind == ShareKind::Object && self.cx.counted(t);
        // A class whose dispose hook may keep `this` (glue/dispose_keeps.rs): true, as only a
        // `using` cleanup asks (sema body/expr/dispose_call.rs), whose hook then runs at the
        // scope's end as in JavaScript, and its `dropDisposed` keeps the object another
        // reference holds (giving it the table whose drop runs no hook) or frees it.
        if self.disposes_kept(t) {
            let _ = self.expr(x);
            return Operand::Const(crate::vir::Const::Bool(true), Ty::Bool);
        }
        if kind != ShareKind::Object || self.cx.lock_counted(t) || !counted {
            // Evaluated for its effects only.
            let _ = self.expr(x);
            return match kind == ShareKind::Object && !counted && !self.cx.lock_counted(t) {
                true => Operand::Const(crate::vir::Const::Bool(true), Ty::Bool),
                false => no(),
            };
        }
        let (place, opt) = match asserted_option(x) {
            Some(o) => (self.place_expr(o), Some(self.sub(o.ty))),
            None => (self.place_expr(x), None),
        };
        if self.dead() {
            return no();
        }
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(out.clone(), Rvalue::Use(no()));
        let done = self.new_block();
        let ptr = match opt {
            Some(o) => {
                let some = self.option_is_some(&place, o);
                let yes = self.new_block();
                self.branch(some, yes, done);
                self.switch_to(yes);
                self.some_payload(&place, o)
            }
            None => place,
        };
        let p = self.count_ptr(Operand::Copy(ptr), t);
        let one = self.alone(p, t);
        self.assign(out.clone(), Rvalue::Use(one));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Does nothing but the one reference `p` lead to the (non-null) counted object of type `t`? Its
    /// count is 1, and it is no array view: the array one stands for is reached through the `any` it
    /// was made from as well, and another conversion of that is the same view, which brings its
    /// elements up to date in place.
    pub(super) fn alone(&mut self, p: Operand, t: TyId) -> Operand {
        let one = self.unique_of(p.clone(), t);
        if !self.cx.array_view(t) {
            return one;
        }
        let payload = self.cx.payload_ty(t);
        let obj = self.operand_place(p, Ty::Ptr);
        let out = Place::local(self.temp(Ty::Bool));
        // A branch, which a loop's copy for plain arrays leaves out (view_unswitch/).
        let view = self.view_tagged(&proj(&obj, Proj::Deref(payload)));
        let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(view, yes, no);
        self.switch_to(yes);
        let never = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(never));
        self.goto(join);
        self.switch_to(no);
        self.assign(out.clone(), Rvalue::Use(one));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// The count word of the (non-null) counted object `p`.
    pub(super) fn count_place(&mut self, p: Operand) -> Place {
        let c = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p, cint(-COUNT, Ty::I64)),
        );
        let Operand::Copy(c) = c else {
            ice("count pointer temp")
        };
        proj(&c, Proj::Deref(Ty::U64))
    }

    /// The address of the count word of the (non-null) counted object `p`.
    pub(super) fn count_addr(&mut self, p: Operand) -> Operand {
        self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p, cint(-COUNT, Ty::I64)),
        )
    }

    /// This function's read mode: `lkMode()`, asked the first time a lock-set object is
    /// counted or written, then kept in a local (2 until asked). A thread enters or leaves read
    /// mode only around a `read` callback, which is a function of its own.
    pub(super) fn lk_mode(&mut self) -> Operand {
        let m = match self.lk_mode {
            Some(m) => m,
            None => {
                let m = self.temp(Ty::U8);
                let init = crate::vir::Stmt::Assign(Place::local(m), Rvalue::Use(cint(2, Ty::U8)));
                self.blocks[0].0.insert(0, init);
                self.block_locs[0].0.insert(0, None);
                self.lk_mode = Some(m);
                m
            }
        };
        let mv = Operand::Copy(Place::local(m));
        let unknown = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, mv.clone(), cint(2, Ty::U8)),
        );
        let (ask, known) = (self.new_block(), self.new_block());
        self.branch(unknown, ask, known);
        self.switch_to(ask);
        self.rw_call(LockCall::LkMode, vec![], Some(Place::local(m)));
        self.goto(known);
        self.switch_to(known);
        mv
    }

    /// Is the mode `m` a reader's: not outside a read, nor in one for the caller (as_caller.rs)?
    pub(super) fn reads_as(&mut self, m: Operand) -> Operand {
        let (op, n) = match self.cx.boxing.as_caller.get() {
            true => (BinOp::Eq, 1),
            false => (BinOp::Ne, 0),
        };
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(op, m, cint(n, Ty::U8)))
    }

    /// `fast` when this function is not in read mode (the usual case), `slow` when it is: both
    /// inline code.
    pub(super) fn lk_split(&mut self, fast: impl FnOnce(&mut Self), slow: impl FnOnce(&mut Self)) {
        self.lk_needed = true;
        match self.mode {
            // Code that never runs in read mode counts inline; code that always does, by read
            // mode's rules (`Work::Checked`, `Work::Read`).
            LkMode::Plain | LkMode::Deferred => return fast(self),
            LkMode::Read => return slow(self),
            LkMode::Checked => {}
        }
        let m = self.lk_mode();
        let reading = self.reads_as(m);
        let (s, f, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(reading, s, f);
        self.switch_to(f);
        fast(self);
        self.goto(join);
        self.switch_to(s);
        slow(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// The `LOCAL` bit of the count word at `c` (a `Bool`): an object a reader made itself.
    pub(super) fn is_local(&mut self, c: &Place) -> Operand {
        let b = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(
                BinOp::BitAnd,
                Operand::Copy(c.clone()),
                cint(LOCAL, Ty::U64),
            ),
        );
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, b, cint(0, Ty::U64)))
    }

    /// One more reference to the (non-null) counted object `p` of type `ty`. In read mode only
    /// a reader's own objects are counted (std's read_mode.velt).
    pub(super) fn retain_of(&mut self, p: Operand, ty: TyId) {
        if !self.cx.lock_counted(ty) {
            let q = p.clone();
            return self.unless_lasting(&p, ty, |lw| lw.retain(q));
        }
        let q = p.clone();
        self.lk_split(
            |lw| lw.retain(q),
            |lw| {
                let c = lw.count_place(p.clone());
                let mine = lw.is_local(&c);
                let (inc, join) = (lw.new_block(), lw.new_block());
                lw.branch(mine, inc, join);
                lw.switch_to(inc);
                lw.retain(p);
                lw.goto(join);
                lw.switch_to(join);
            },
        );
    }

    /// [`release_as`](Self::release_as) of an object of type `ty`. In read mode an object the
    /// reader did not make is never released (it was never counted).
    pub(super) fn release_of(
        &mut self,
        p: Operand,
        ty: TyId,
        weak: bool,
        last: impl FnOnce(&mut Self),
    ) {
        let q = p.clone();
        self.unless_lasting(&p, ty, |lw| lw.release_counted(q, ty, weak, last));
    }

    /// [`Self::release_of`] of an object that doesn't last.
    fn release_counted(&mut self, p: Operand, ty: TyId, weak: bool, last: impl FnOnce(&mut Self)) {
        // A tracked cycle-capable class: the plain release, the collector finding its garbage
        // among the objects it tracks from their allocation (`object_alloc`); an object in no
        // set (sent from another task) joins this task's when it stays shared.
        if self.cx.tracked_class(ty) {
            return self.release_tracked(p, ty, weak, last);
        }
        if self.cx.freezable(ty) {
            // Never lock-set (boxing/locks.rs): the count compared without the frozen bit.
            return match weak {
                true => self.release_weak(p, false, true, last),
                false => self.release_frozen(p, last),
            };
        }
        if !self.cx.lock_counted(ty) {
            if weak && self.cx.is_class(ty) && self.cx.slot_target(ty) {
                return self.release_weak(p, true, false, last);
            }
            return self.release_as(p, weak, last);
        }
        let deferred = self.mode == LkMode::Deferred && !weak;
        let freed = p.clone();
        let gone = self.temp(Ty::U8);
        self.assign(Place::local(gone), Rvalue::Use(cint(0, Ty::U8)));
        let (q, r) = (p.clone(), p.clone());
        self.lk_split(
            |lw| lw.masked_release(q, gone),
            |lw| {
                let c = lw.count_place(r.clone());
                let mine = lw.is_local(&c);
                let (rel, join) = (lw.new_block(), lw.new_block());
                lw.branch(mine, rel, join);
                lw.switch_to(rel);
                lw.masked_release(r, gone);
                lw.goto(join);
                lw.switch_to(join);
            },
        );
        let g = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Ne,
                Operand::Copy(Place::local(gone)),
                cint(0, Ty::U8),
            ),
        );
        let (last_bb, join) = (self.new_block(), self.new_block());
        self.branch(g, last_bb, join);
        self.switch_to(last_bb);
        match deferred {
            // Its count stays 1: the drop glue releases it after the reads.
            true => {
                let glue = self.cx.func(Work::Glue(Glue::Drop, ty));
                self.rw_call(LockCall::FreeAfterReads, vec![freed, cfunc(glue)], None);
            }
            // Code whose mode is asked may run for the caller in a read (`lkAsCaller`): as above.
            false if self.mode == LkMode::Checked && !weak && self.cx.boxing.as_caller.get() => {
                let m = self.lk_mode();
                let caller =
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, m, cint(2, Ty::U8)));
                let (later, now, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(caller, later, now);
                self.switch_to(later);
                let glue = self.cx.func(Work::Glue(Glue::Drop, ty));
                self.rw_call(LockCall::FreeAfterReads, vec![freed, cfunc(glue)], None);
                self.goto(done);
                self.switch_to(now);
                last(self);
                self.goto(done);
                self.switch_to(done);
            }
            false => last(self),
        }
        self.goto(join);
        self.switch_to(join);
    }

    /// Release one reference to the counted object `p` whose count word may carry the `LOCAL`
    /// bit: `gone` becomes 1 when it was the last one, else the count goes down.
    fn masked_release(&mut self, p: Operand, gone: crate::vir::Local) {
        let c = self.count_place(p);
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let k = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, n.clone(), cint(COUNT_MASK, Ty::U64)),
        );
        let one = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, k, cint(1, Ty::U64)));
        let (last_bb, dec_bb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(one, last_bb, dec_bb);
        self.switch_to(last_bb);
        self.assign(Place::local(gone), Rvalue::Use(cint(1, Ty::U8)));
        self.goto(join);
        self.switch_to(dec_bb);
        let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, n, cint(1, Ty::U64)));
        self.assign(c, Rvalue::Use(m));
        self.goto(join);
        self.switch_to(join);
    }

    /// Is the counted object `p` of type `ty` referenced once (a branch condition)? A reader of
    /// an `RwLock` never sees an object it shares as unique.
    pub(super) fn unique_of(&mut self, p: Operand, ty: TyId) -> Operand {
        if !self.cx.lock_counted(ty) {
            let c = Operand::Copy(self.count_place(p));
            if self.cx.tracked_class(ty) {
                let weak = self.cx.weak_capable(ty);
                return self.tracked_unique(c, weak);
            }
            let one = Rvalue::Binary(BinOp::Eq, c, cint(1, Ty::U64));
            return self.rvalue_temp(Ty::Bool, one);
        }
        let one = self.temp(Ty::U8);
        let q = p.clone();
        self.lk_split(
            |lw| {
                let c = lw.count_place(q);
                let k = lw.rvalue_temp(
                    Ty::U64,
                    Rvalue::Binary(BinOp::BitAnd, Operand::Copy(c), cint(COUNT_MASK, Ty::U64)),
                );
                let b = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, k, cint(1, Ty::U64)));
                lw.assign(Place::local(one), Rvalue::Cast(b, Ty::U8));
            },
            |lw| {
                // `LOCAL | 1`: the reader's own, referenced once.
                let c = lw.count_place(p);
                let b = lw.rvalue_temp(
                    Ty::Bool,
                    Rvalue::Binary(BinOp::Eq, Operand::Copy(c), cint(LOCAL | 1, Ty::U64)),
                );
                lw.assign(Place::local(one), Rvalue::Cast(b, Ty::U8));
            },
        );
        self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, Operand::Copy(Place::local(one)), cint(0, Ty::U8)),
        )
    }

    /// About to write the counted object `p` of type `ty`: stops a reader of an `RwLock` that
    /// writes an object other readers read.
    pub(super) fn write_barrier(&mut self, p: Operand, ty: TyId) {
        if self.cx.lock_counted(ty) {
            self.lk_split(
                |_| {},
                |lw| {
                    // `LOCAL` without `STORED`: the reader's own, not stored outside since.
                    let c = lw.count_place(p.clone());
                    let bits = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(
                            BinOp::BitAnd,
                            Operand::Copy(c),
                            cint(LOCAL | STORED, Ty::U64),
                        ),
                    );
                    let mine = lw.rvalue_temp(
                        Ty::Bool,
                        Rvalue::Binary(BinOp::Eq, bits, cint(LOCAL, Ty::U64)),
                    );
                    let (ok, stop) = (lw.new_block(), lw.new_block());
                    lw.branch(mine, ok, stop);
                    lw.switch_to(stop);
                    let c = lw.count_addr(p);
                    lw.rw_call(LockCall::LkWrite, vec![c], None);
                    lw.goto(ok);
                    lw.switch_to(ok);
                },
            );
        }
    }

    /// The object of type `ty` at `p` leaves a `read` callback (transferred out of it): no longer
    /// the reader's own, unless the thread stays in read mode (the result of a `read` nested in
    /// another, which the outer reader made: `lkLeave`, which is told the kind of
    /// transfer under way, std's `xferKeeps`).
    pub(super) fn leave_read(&mut self, p: Operand, ty: TyId) {
        if !self.cx.lock_counted(ty) {
            return;
        }
        let q = p.clone();
        self.lk_split(
            |lw| {
                let c = lw.count_place(q);
                let k = lw.rvalue_temp(
                    Ty::U64,
                    Rvalue::Binary(
                        BinOp::BitAnd,
                        Operand::Copy(c.clone()),
                        cint(COUNT_MASK, Ty::U64),
                    ),
                );
                lw.assign(c, Rvalue::Use(k));
            },
            |lw| {
                let c = lw.count_place(p.clone());
                let mine = lw.is_local(&c);
                let (leave, done) = (lw.new_block(), lw.new_block());
                lw.branch(mine, leave, done);
                lw.switch_to(leave);
                let c = lw.count_addr(p.clone());
                // Its glue releases the reference a nested reader's store keeps until the reads end.
                let glue = cfunc(lw.cx.func(Work::Glue(Glue::Drop, ty)));
                let keeps = lw.temp(Ty::U8);
                lw.xfer_keeps(Place::local(keeps));
                let keeps = Operand::Copy(Place::local(keeps));
                lw.rw_call(LockCall::LkLeave, vec![c, p, glue, keeps], None);
                lw.goto(done);
                lw.switch_to(done);
            },
        );
    }

    /// [`counted_alloc`](Self::counted_alloc) of a value of type `ty`: one made in a `read`
    /// callback is the reader's own (lock set). Its `any` table is there, unless it is a copy
    /// ([`Self::counted_alloc_copy`]).
    pub(super) fn counted_alloc_of(&mut self, layout: Ty, ty: TyId) -> Operand {
        debug_assert!(
            self.dead() || !self.cx.unmade(ty),
            "ICE: a `{}` is allocated, and its `any` table isn't built (`note_made`)",
            self.cx.type_name(ty)
        );
        self.counted_alloc_copy(layout, ty)
    }

    /// [`Self::counted_alloc_of`] for the copy of a value there is, which was made elsewhere.
    pub(super) fn counted_alloc_copy(&mut self, layout: Ty, ty: TyId) -> Operand {
        // A list, an object literal, a copy: a reader's may close a ring as its objects may.
        self.note_made_in_read(ty);
        let p = self.counted_alloc(layout);
        if self.cx.tracked_class(ty) {
            // As `object_alloc`'s: a collection may reach it before every field is written.
            let (size, _) = self.cx.size_align(layout);
            self.push_stmt(crate::vir::Stmt::MemSet {
                dst: p.clone(),
                byte: cint(0, Ty::U8),
                len: cint(i128::from(size), Ty::U64),
            });
        }
        if self.cx.lock_counted(ty) {
            let q = p.clone();
            self.lk_split(
                |_| {},
                |lw| {
                    let c = lw.count_place(q);
                    let m = lw.rvalue_temp(
                        Ty::U64,
                        Rvalue::Binary(
                            BinOp::BitOr,
                            Operand::Copy(c.clone()),
                            cint(LOCAL, Ty::U64),
                        ),
                    );
                    lw.assign(c, Rvalue::Use(m));
                },
            );
        }
        p
    }

    /// One more reference to the (non-null) counted object `p`.
    pub(super) fn retain(&mut self, p: Operand) {
        let c = self.count_place(p);
        self.locals[c.local.0 as usize].counts_live = true;
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Add, Operand::Copy(c.clone()), cint(1, Ty::U64)),
        );
        self.assign(c, Rvalue::Use(n));
    }

    /// Release one reference to the (non-null) counted object `p`: `last` runs (and must free
    /// the object) when it was the only one; otherwise the count goes down. The unique case
    /// reads the count once and never writes it.
    pub(super) fn release(&mut self, p: Operand, last: impl FnOnce(&mut Self)) {
        self.release_as(p, false, last);
    }

    /// [`release`](Self::release) of an object of a type that is weak-capable when `weak`
    /// (boxing/weak.rs): its count word may carry `RC_WEAK`, the sign bit, so the shared path
    /// tests `c as i64 > 1`, `c == 1` is the unique path, and anything else is weakly held. A
    /// weakly held object without `RC_GATED` (bit 62: no weak map key, rt_abi.md "Weak
    /// references") whose count stays above 0 is decremented inline; else std's `weakRelease`
    /// (std/lang/hooks/weak.velt) is called, which removes the object from every weak map and
    /// `WeakRef` when this was its last reference (then `last` runs, as on the unique path).
    pub(super) fn release_as(&mut self, p: Operand, weak: bool, last: impl FnOnce(&mut Self)) {
        if weak {
            return self.release_weak(p, false, false, last);
        }
        let c = self.count_place(p);
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let one = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, n.clone(), cint(1, Ty::U64)),
        );
        let (last_bb, dec_bb, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(one, last_bb, dec_bb);
        self.switch_to(last_bb);
        last(self);
        self.goto(join);
        self.switch_to(dec_bb);
        let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, n, cint(1, Ty::U64)));
        self.assign(c, Rvalue::Use(m));
        self.goto(join);
        self.switch_to(join);
    }

    /// The weak-capable release; `slot`: the object may be weakly held by `weak` fields alone
    /// (weak_fields.rs `slot_target`), so a weakly held one without a gate is decremented inline;
    /// `frozen`: a freezable type's, whose tests leave out the frozen bit (frozen_mark.rs), which
    /// a decrement keeps.
    fn release_weak(&mut self, p: Operand, slot: bool, frozen: bool, last: impl FnOnce(&mut Self)) {
        let c = self.count_place(p.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let t = match frozen {
            true => self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(
                    BinOp::BitAnd,
                    n.clone(),
                    cint(!super::frozen_mark::FROZEN, Ty::U64),
                ),
            ),
            false => n.clone(),
        };
        let s = self.rvalue_temp(Ty::I64, Rvalue::Cast(t.clone(), Ty::I64));
        let shared = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Gt, s, cint(1, Ty::I64)));
        let (dec_bb, other, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(shared, dec_bb, other);
        self.switch_to(dec_bb);
        let m = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, n.clone(), cint(1, Ty::U64)),
        );
        self.assign(c, Rvalue::Use(m));
        self.goto(join);
        self.switch_to(other);
        let one = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, t.clone(), cint(1, Ty::U64)),
        );
        let (last_bb, cold) = (self.new_block(), self.new_block());
        match slot {
            false => self.branch(one, last_bb, cold),
            true => {
                // Weakly held without a release gate (`RC_GATED` clear) and not the last
                // reference: a plain decrement, as `weakRelease` would make it. `c << 1` drops
                // `RC_WEAK` and puts `RC_GATED` in the sign bit: `(c << 1) as i64 > 2` is both.
                let gated = self.new_block();
                self.branch(one, last_bb, gated);
                self.switch_to(gated);
                let x = Rvalue::Binary(BinOp::Shl, t, cint(1, Ty::U64));
                let x = self.rvalue_temp(Ty::U64, x);
                let x = self.rvalue_temp(Ty::I64, Rvalue::Cast(x, Ty::I64));
                let plain = Rvalue::Binary(BinOp::Gt, x, cint(2, Ty::I64));
                let plain = self.rvalue_temp(Ty::Bool, plain);
                self.branch(plain, dec_bb, cold);
            }
        }
        self.switch_to(cold);
        let obj = ty::USize::arg(self.as_usize(p));
        let gone = hooks::weak_release(self, Construct::Weak, obj)
            .emit(self)
            .op();
        self.branch(gone, last_bb, join);
        self.switch_to(last_bb);
        last(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// A new counted object holding one `layout` value (uninitialized), count 1: the payload
    /// pointer. The count is the word just before the payload; the block starts
    /// [`counted_header`] bytes before it, so a payload aligned beyond 8 (an `@align(n)` struct
    /// in it) starts at a multiple of its alignment.
    pub(super) fn counted_alloc(&mut self, layout: Ty) -> Operand {
        let (size, align) = self.cx.size_align(layout);
        let header = counted_header(align);
        self.counted_alloc_with(size, header, header)
    }

    /// [`counted_alloc`](Self::counted_alloc) of `size` bytes with `header` bytes in front of
    /// the payload (at least the count word, a multiple of 8), in a block aligned to `align`: a
    /// payload whose alignment is needed at an offset into it (a generator's state) chooses its
    /// own header. [`counted_free_with`](Self::counted_free_with) frees it.
    pub(super) fn counted_alloc_with(&mut self, size: u32, header: i128, align: i128) -> Operand {
        if header < COUNT || header % COUNT != 0 {
            ice("a counted object's header is not whole words");
        }
        let block = self.temp(Ty::Ptr);
        self.call_rt(
            Rt::Alloc,
            vec![
                cint(i128::from(size) + header, Ty::U64),
                cint(align, Ty::U64),
            ],
            Some(Place::local(block)),
        );
        // The count is the word before the payload: the block's first for the usual 8-byte
        // header (written before the payload pointer is made, as it always was), else the
        // header's last.
        if header == COUNT {
            let count = proj(&Place::local(block), Proj::Deref(Ty::U64));
            self.assign(count, Rvalue::Use(cint(1, Ty::U64)));
        }
        let payload = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(
                BinOp::PtrAdd,
                Operand::Copy(Place::local(block)),
                cint(header, Ty::I64),
            ),
        );
        if header != COUNT {
            let at = Rvalue::Binary(BinOp::PtrAdd, payload.clone(), cint(-COUNT, Ty::I64));
            let Operand::Copy(at) = self.rvalue_temp(Ty::Ptr, at) else {
                ice("a temp is a place");
            };
            self.assign(
                proj(&at, Proj::Deref(Ty::U64)),
                Rvalue::Use(cint(1, Ty::U64)),
            );
        }
        payload
    }

    /// [`Self::counted_free`] of the box `p` of a value of the boxed type `ty`: out of its owner's tracked
    /// set first, where it may be in one.
    pub(super) fn boxed_free(&mut self, p: Operand, ty: TyId) {
        if self.cx.tracked_class(ty) {
            self.leave_set(p.clone());
        }
        let payload = self.cx.payload_ty(ty);
        self.counted_free(p, payload);
    }

    /// The tracked object `p`, about to be freed, leaves its owner's set: in a debug build by a call, as
    /// every tracked type has this code.
    pub(super) fn leave_set(&mut self, p: Operand) {
        match self.cx.shapes.wanted {
            true => self.untrack_sent(p),
            false => self.untrack(p),
        }
    }

    /// Free the counted object `p` holding one `layout` value (its contents already dropped).
    pub(super) fn counted_free(&mut self, p: Operand, layout: Ty) {
        let (size, align) = self.cx.size_align(layout);
        let header = counted_header(align);
        self.counted_free_with(p, size, header, header);
    }

    /// Free the counted object `p` that [`counted_alloc_with`](Self::counted_alloc_with) made
    /// with the same `size`, `header` and `align`.
    pub(super) fn counted_free_with(&mut self, p: Operand, size: u32, header: i128, align: i128) {
        let block = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p, cint(-header, Ty::I64)),
        );
        self.call_rt(
            Rt::Free,
            vec![
                block,
                cint(i128::from(size) + header, Ty::U64),
                cint(align, Ty::U64),
            ],
            None,
        );
    }
}

/// The option `o` of `o!` (sema's `match o { Some(b) => b, _ => … }`), else None.
fn asserted_option(x: &velt_sema::hir::Expr) -> Option<&velt_sema::hir::Expr> {
    use velt_sema::hir::{ExprKind, PatKind};
    let ExprKind::Match { scrutinee, arms } = &x.kind else {
        return None;
    };
    let first = arms.first()?;
    let PatKind::Some(inner) = &first.pat.kind else {
        return None;
    };
    let PatKind::Binding(b, _) = &inner.kind else {
        return None;
    };
    match (&first.guard, &first.body.kind) {
        (None, ExprKind::Local(l, _)) if l == b && arms.len() == 2 => Some(scrutinee),
        _ => None,
    }
}
