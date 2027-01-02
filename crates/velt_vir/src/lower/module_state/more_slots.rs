//! A save that adds or takes out a slot of the module state. The names kept (velt_sema `closure_names/slots.rs`)
//! leave each of the others its place and its key, so the code that reaches one stays, and so do the functions that
//! initialize and drop one. What is built again is what is of all of them: the descriptor and who names it, the
//! initializers of several, the drop and the copy.

use velt_sema::hir;

use super::super::whole::Whole;
use super::super::{cint, ice, Cx, FnLower, FuncId, Work};
use super::unread::of_all_slots;
use super::{Access, Slots};
use crate::vir::{self, Const, Operand, Place, Rvalue, StaticId, Ty};

impl Cx<'_> {
    /// How large a block for slots of `size` bytes is: for `velt dev` with room for those of later versions, which
    /// take the block over.
    pub(super) fn with_room(&self, size: u64) -> u64 {
        match self.jit {
            true => (size + 1024).next_multiple_of(4096),
            false => size,
        }
    }

    /// The number of the slot at place `i` by which the running program knows it (`hir::ModuleState::key`).
    pub(in crate::lower) fn state_key(&self, i: u32) -> u32 {
        (self.hir.module_state()).map_or(i, |m| m.key(i, self.jit))
    }

    /// Does the initializer of slot `i` await, so that only the root file's `main` evaluates it
    /// ([`FnLower::fill_slot`])?
    pub(in crate::lower) fn slot_awaits(&self, i: u32) -> bool {
        let slot = (self.hir.module_state()).and_then(|m| m.slots.get(i as usize));
        let Some(hir::Def::Global(g)) = slot.map(|&d| self.hir.def(d)) else {
            return false;
        };
        let mut awaits = false;
        super::walk_expr_all(&g.init, &mut |e| {
            awaits |= matches!(e.kind, hir::ExprKind::Await(_))
        });
        awaits
    }

    /// The slots from the `from`th to before the `to`th in initialization order; none where there is none.
    pub(super) fn root_slots(&self, from: u32, to: u32) -> Option<Slots> {
        let order = self.hir.module_state()?.in_order();
        let of = order.get(from as usize..to as usize)?;
        Some(Slots::Root(*of.first()?, *of.last()?))
    }

    /// Takes over the module state of the program lowered now, after `old`: the functions to build again, or why
    /// it is lowered whole.
    pub(in crate::lower) fn more_slots(
        &mut self,
        old: Option<&hir::Program>,
    ) -> Result<Vec<(FuncId, Work)>, String> {
        let Some(old) = old else { return Ok(vec![]) };
        let (was, now) = (&old.module_state, self.hir.module_state());
        // (Which functions it lists is compared elsewhere.)
        let of = |m: &hir::ModuleState| {
            let m = m.clone();
            (m.slots, m.keys, m.gone, m.deferred, m.process)
        };
        if was.as_ref().map(of) == now.map(of) {
            return Ok(vec![]);
        }
        let (Some(was), Some(now), true) = (was, now, self.jit) else {
            return Err("the edit changes which slots module state has".into());
        };
        let first = was.slots.len() as u32;
        // (What a place that is gone holds is some other's.)
        let same = |i: u32| {
            let at = i as usize;
            now.key(i, true) == was.key(i, true)
                && (now.is_gone(i) || !was.is_gone(i) && now.slots.get(at) == was.slots.get(at))
                && now.process.contains(&i) == (was.process.contains(&i) && !now.is_gone(i))
        };
        if !(0..first).all(same) || !self.same_start(was.ty, now.ty) {
            return Err("the edit moves module state's slots".into());
        }
        self.slot_index = super::slot_index(self.hir);
        self.module_desc = None;
        self.open_slots(first);
        let again = (self.work_map.iter())
            .filter(|(w, _)| of_all_slots(w) || w.module_access())
            .filter(|(w, _)| !self.initializes_gone(w))
            .map(|(w, &f)| (f, w.clone()));
        Ok(again.collect())
    }

    /// Does a block of the state with the slots' types `now` start as one of `was` does?
    fn same_start(&mut self, was: hir::TyId, now: hir::TyId) -> bool {
        let [was, now] = [was, now].map(|t| {
            let t = self.state_ty_of(t);
            match self.ty(t) {
                Ty::Agg(a) => self.aggs[a.0 as usize].fields.clone(),
                _ => vec![],
            }
        });
        let alike = |((a, at), (b, bt)): (&(Ty, u32), &(Ty, u32))| {
            at == bt && self.size_align(*a) == self.size_align(*b)
        };
        was.len() <= now.len() && was.iter().zip(&now).all(alike)
    }

    /// Is `w` the initializer of slots of which the first or the last is gone? No code calls it any more.
    pub(super) fn initializes_gone(&self, w: &Work) -> bool {
        let Work::ModuleInit(Slots::Root(first, last)) = w else {
            return false;
        };
        (self.hir.module_state()).is_none_or(|m| m.is_gone(*first) || m.is_gone(*last))
    }
}

impl FnLower<'_, '_> {
    /// The slots with a key below `n` of the block at `state` may be read from now on, and no other.
    pub(in crate::lower) fn slots_ready(&mut self, state: vir::Local, n: i128) {
        let ready = self.cx.func(Work::ModuleAccess(Access::Ready));
        let args = vec![Operand::Copy(Place::local(state)), cint(n, Ty::U64)];
        self.call(vir::Callee::Func(ready), args, None, false);
    }

    /// The address of module descriptor `desc`, as a hook's `usize` argument.
    pub(in crate::lower) fn desc_arg(&mut self, desc: StaticId) -> Operand {
        let p = Operand::Const(Const::Static(desc), Ty::Ptr);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64))
    }
}

/// The place of each slot of `hir`'s module state.
pub(in crate::lower) fn slot_index(hir: Whole<'_>) -> rustc_hash::FxHashMap<hir::DefId, u32> {
    (hir.module_state().iter())
        .flat_map(|m| m.in_order().into_iter().map(|i| (m.slots[i as usize], i)))
        .collect()
}

impl FnLower<'_, '_> {
    /// `Intrinsic::InitSlots(from, to)`: the root file's slots `from..to`, where the root
    /// file's statements reach their declarations.
    pub(in crate::lower) fn init_slots(&mut self, from: u32, to: u32) {
        let block = self.whole_block();
        let slots =
            (self.cx.root_slots(from, to)).unwrap_or_else(|| ice("the initializers of no slot"));
        let f = self.cx.func(Work::ModuleInit(slots));
        self.call(vir::Callee::Func(f), vec![block], None, false);
    }
    /// `Intrinsic::InitSlots(n, _)` of the value `v`: the `n`th slot in initialization order, whose initializer the root file's statements
    /// evaluate themselves, as it awaits. An error it throws is one of theirs. What reads the slot before
    /// stops with Node's `ReferenceError`.
    pub(in crate::lower) fn fill_slot(&mut self, n: u32, v: &hir::Expr) {
        let ty = v.ty;
        let v = self.consume(v);
        let ty = self.cx.canon(ty);
        let v = self.detach(v, ty);
        if self.dead() {
            return;
        }
        let order = (self.cx.hir.module_state()).map_or(vec![], |m| m.in_order());
        let Some(&i) = order.get(n as usize) else {
            ice("the value of no slot")
        };
        // After the value: another thread may have waited for the block meanwhile.
        let block = self.whole_block();
        let state = self.temp(Ty::Ptr);
        self.assign(Place::local(state), Rvalue::Use(block));
        let at = self.slot_in(Operand::Copy(Place::local(state)), i);
        self.store(at.clone(), v);
        self.make_last(i, &at, state);
        let last = order.last() == Some(&i);
        let ready = match last {
            true => i128::from(u64::MAX),
            false => i128::from(self.cx.state_key(i)) + 1,
        };
        self.slots_ready(state, ready);
    }
}
