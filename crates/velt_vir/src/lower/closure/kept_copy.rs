//! The copies a callee keeps of a closure it borrows are one function (#1417). A closure literal
//! given to a function value lives in the caller's frame, and copying it to keep it makes a counted
//! environment. In a program that compares functions, the first copy leaves its environment with
//! the frame's, and a later one shares it: `hs.push(h); return () => hs.includes(h);` keeps `h`
//! once. Nothing is allocated where nothing is kept.
//!
//! The frame's environment has the address of a slot in its third word (the transfer entry of a
//! counted one, null for a frame's here: [`FnLower::transfer_closure`] copies a frame's first).
//! The slot is the environment word of a function value of the caller, `{ code, null }` until the
//! first copy, which holds a reference and is dropped like any value of the caller's. Comparing
//! two function values and hashing one look through it ([`FnLower::kept_env`]), so the callee's
//! borrowed `h` is the one it kept.
//!
//! Only closures `hir::Program::kept_closures` lists get a slot.

use velt_sema::hir::TyId;

use crate::lower::operand::proj;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// The header words of an environment (closure.rs `ENV_HEADER`).
const DROP: u32 = 0;
const CLONE: u32 = 1;
const SLOT: u32 = 2;

impl Cx<'_> {
    /// Do frame environments have a slot for a kept copy, or null, in their third word?
    pub(in crate::lower) fn shares_kept_copies(&self) -> bool {
        self.fn_identity() && !self.hir.kept_closures().is_empty()
    }
}

impl FnLower<'_, '_> {
    /// Fills the third word of frame environment `env` of a closure with `code` and type `ty`:
    /// the address of a new slot if it is one the callee may keep (`kept`), else null.
    pub(in crate::lower) fn kept_copy_slot(
        &mut self,
        env: &Operand,
        code: &Operand,
        ty: TyId,
        kept: bool,
    ) {
        if !self.cx.shares_kept_copies() {
            return;
        }
        let slot = match kept {
            true => {
                let ca = self.cx.closure_agg();
                let first = self.temp(Ty::Agg(ca));
                let none = vec![code.clone(), cint(0, Ty::Ptr)];
                self.assign(Place::local(first), Rvalue::Aggregate(ca, none));
                let ty = self.sub(ty);
                self.own_temp(first, ty);
                self.addr(proj(&Place::local(first), Proj::Field(1)))
            }
            false => cint(0, Ty::Ptr),
        };
        let word = self.env_word(env, SLOT);
        self.assign(word, Rvalue::Use(slot));
    }

    /// Word `k` of the header of environment `env`.
    fn env_word(&mut self, env: &Operand, k: u32) -> Place {
        // Three words: the entries' aggregate of two, and the one behind it.
        let ca = self.cx.closure_agg();
        let (word, _) = self.cx.size_align(Ty::Ptr);
        let (at, k) = match k {
            SLOT => {
                let third = Rvalue::Binary(
                    BinOp::PtrAdd,
                    env.clone(),
                    cint(2 * i128::from(word), Ty::I64),
                );
                (self.rvalue_temp(Ty::Ptr, third), 0)
            }
            k => (env.clone(), k),
        };
        let p = self.operand_place(at, Ty::Ptr);
        match k {
            0 => proj(&p, Proj::Deref(Ty::Ptr)),
            _ => proj(&proj(&p, Proj::Deref(Ty::Agg(ca))), Proj::Field(k)),
        }
    }

    fn read_word(&mut self, env: &Operand, k: u32) -> Operand {
        let p = self.env_word(env, k);
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(p)))
    }

    /// A copy of frame environment `env` to keep, made by its clone entry `clone` or shared with
    /// the copy kept first.
    pub(in crate::lower) fn keep_frame_env(&mut self, env: Operand, clone: Operand) -> Operand {
        let make =
            |lw: &mut Self, env| lw.call_entry(clone.clone(), vec![env], vec![Ty::Ptr], Ty::Ptr);
        if !self.cx.shares_kept_copies() {
            return make(self, env);
        }
        let out = Place::local(self.temp(Ty::Ptr));
        let slot = self.read_word(&env, SLOT);
        let (has, plain, done) = (self.new_block(), self.new_block(), self.new_block());
        let is = self.non_null(slot.clone());
        self.branch(is, has, plain);
        self.switch_to(plain);
        let new = make(self, env.clone());
        self.assign(out.clone(), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(has);
        let first = self.operand_place(slot, Ty::Ptr);
        let first = proj(&first, Proj::Deref(Ty::Ptr));
        let old = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(first.clone())));
        let (made, none) = (self.new_block(), self.new_block());
        let is = self.non_null(old);
        self.branch(is, made, none);
        self.switch_to(none);
        let new = make(self, env);
        self.assign(first.clone(), Rvalue::Use(new));
        self.goto(made);
        self.switch_to(made);
        let one = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(first)));
        self.retain(one.clone());
        self.assign(out.clone(), Rvalue::Use(one));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// A clone of environment `env` by its clone entry `clone`; of a frame one, the copy kept.
    pub(in crate::lower) fn clone_env(&mut self, env: Operand, clone: Operand) -> Operand {
        if !self.cx.shares_kept_copies() {
            return self.call_entry(clone, vec![env], vec![Ty::Ptr], Ty::Ptr);
        }
        let out = Place::local(self.temp(Ty::Ptr));
        let drop = self.read_word(&env, DROP);
        let (counted, frame, done) = (self.new_block(), self.new_block(), self.new_block());
        let is = self.non_null(drop);
        self.branch(is, counted, frame);
        self.switch_to(counted);
        let new = self.call_entry(clone.clone(), vec![env.clone()], vec![Ty::Ptr], Ty::Ptr);
        self.assign(out.clone(), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(frame);
        let new = self.keep_frame_env(env, clone);
        self.assign(out.clone(), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The function value at `p` with the environment that stands for it: of a frame one, the
    /// copy kept of it, if there is one.
    pub(in crate::lower) fn kept_env(&mut self, p: &Place) -> Place {
        if !self.cx.shares_kept_copies() {
            return p.clone();
        }
        let ca = self.cx.closure_agg();
        let out = Place::local(self.temp(Ty::Agg(ca)));
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(p.clone())));
        let done = self.new_block();
        let (env, bit) = self.closure_env(p);
        let nn = self.non_null(env.clone());
        self.when(nn, done);
        let drop = self.read_word(&env, DROP);
        let frame = self.new_block();
        let counted = self.non_null(drop);
        self.branch(counted, done, frame);
        self.switch_to(frame);
        let slot = self.read_word(&env, SLOT);
        let has = self.non_null(slot.clone());
        self.when(has, done);
        let first = self.operand_place(slot, Ty::Ptr);
        let first = Operand::Copy(proj(&first, Proj::Deref(Ty::Ptr)));
        let first = self.rvalue_temp(Ty::Ptr, Rvalue::Use(first));
        let has = self.non_null(first.clone());
        self.when(has, done);
        let first = self.retag_env(first, bit);
        self.assign(proj(&out, Proj::Field(1)), Rvalue::Use(first));
        self.goto(done);
        self.switch_to(done);
        out
    }

    /// Before a function value at `place` moves to another task: a frame environment, whose third
    /// word is no transfer entry here, copied to a counted one.
    pub(in crate::lower) fn keep_before_transfer(&mut self, place: &Place) {
        if !self.cx.shares_kept_copies() {
            return;
        }
        let done = self.new_block();
        let (env, bit) = self.closure_env(place);
        let nn = self.non_null(env.clone());
        self.when(nn, done);
        let drop = self.read_word(&env, DROP);
        let frame = self.new_block();
        let counted = self.non_null(drop);
        self.branch(counted, done, frame);
        self.switch_to(frame);
        let clone = self.read_word(&env, CLONE);
        let has = self.non_null(clone.clone());
        self.when(has, done);
        let new = self.keep_frame_env(env, clone);
        let new = self.retag_env(new, bit);
        self.assign(proj(place, Proj::Field(1)), Rvalue::Use(new));
        self.goto(done);
        self.switch_to(done);
    }
}
