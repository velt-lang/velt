//! The word of an atomic while the other arguments of its operation run (#6053). An `Atomic` is
//! used where it is, never copied or shared, so `w.at[0]!.add(f(p))` works on the element `f` may
//! free: `f` may give `p.at` another array through another name for the object, or move the
//! array's elements by a `push`. The value the atomic is in (the array, the object) is shared
//! for the statement instead, and the word's address taken once the arguments are evaluated.
//!
//! An element the arguments removed from the array is gone then. The operation on a number is on a
//! copy of the word, which nothing else sees; on a reference it stops as an element read does.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, Callee, ExprKind as K, Intrinsic, TyId, TyKind, UseMode};

use super::operand::proj;
use super::replaceable::Scan;
use super::{Cx, FnLower};
use crate::vir::{BinOp, BlockId, Local, Operand, Place, Proj, Rvalue, Ty};

/// An atomic whose address isn't taken yet.
pub(super) struct HeldAtomic {
    /// The value it is in, held.
    base: Place,
    base_ty: TyId,
    part: Part,
    atomic_ty: TyId,
    /// Where the address goes.
    ptr: Local,
}

/// Which part of the value the atomic is.
enum Part {
    Field(u32),
    /// The element at an index (of the VIR type), and a copy of its word when that is a number.
    Elem(Operand, Ty, Option<Local>),
}

impl FnLower<'_, '_> {
    /// The address of the word of the atomic `a`, whose operation has the arguments `rest`, when
    /// they may free or move it: a pointer that [`settled_atomic`](Self::settled_atomic) sets
    /// once they are evaluated. `None` when it stays where it is.
    pub(super) fn held_atomic(&mut self, a: &hir::Expr, rest: &[hir::Expr]) -> Option<Operand> {
        let (base, index) = match &a.kind {
            K::Field { base, index, .. } => (base, Err(*index)),
            K::Index { base, index, .. } => (base, Ok(index)),
            _ => return None,
        };
        if self.dead() || !rest.iter().any(|x| self.may_change_memory(x)) {
            return None;
        }
        // Frozen: nothing replaces it, and nothing may count it.
        if self.frozen_root(a) {
            return None;
        }
        let atomic_ty = self.sub(a.ty);
        let targs = self.targs.clone();
        let args = |cx: &mut Cx, s: &mut Scan| rest.iter().for_each(|x| cx.scan_expr(x, s));
        if typed_path(base) && !self.cx.may_free_atomics(&targs, args) {
            return None;
        }
        // Reached through no counted object or shared cell, it has this one name: an argument that
        // frees it is refused (sema `ownership/exclusive`). Asked of the value it is in, as a part
        // borrowed through a counted object is counted itself.
        let base_ty = self.sub(base.ty);
        let counted = self.through_counted(base, base_ty) || self.cx.counted(base_ty);
        if !counted && !self.in_shared_cell(base) {
            return None;
        }
        let v = self.expr(base);
        let v = self.share_value(v, base_ty);
        let v = self.own_value(v, base_ty);
        let base = self.place_of(v, base_ty);
        let part = match index {
            Err(field) => Part::Field(field),
            Ok(index) => {
                let ity = self.vty(index.ty);
                let i = self.expr(index);
                let i = self.rvalue_temp(ity, Rvalue::Use(i));
                let arr = self.content(&base, base_ty);
                let elem = self.elem_place_checked(&arr, base_ty, i.clone(), ity);
                let cell = self.field_place(&elem, atomic_ty, 0);
                let word = self.cx.atomic_number(atomic_ty).map(|number| {
                    let vt = self.cx.ty(number);
                    self.copy_to_temp(Operand::Copy(cell), vt)
                });
                Part::Elem(i, ity, word)
            }
        };
        let ptr = self.temp(Ty::Ptr);
        self.held_atomics.push(HeldAtomic {
            base,
            base_ty,
            part,
            atomic_ty,
            ptr,
        });
        Some(Operand::Copy(Place::local(ptr)))
    }

    /// Do the elements, of type `elem`, of the array a loop holds stay where they are while
    /// `body` runs, as they are atomics it can't free?
    pub(super) fn atomics_stay(&mut self, elem: TyId, body: &hir::Block) -> bool {
        let atomic = matches!(self.cx.kind(elem), TyKind::Adt(d, _)
            if super::atomic::is_atomic(self.cx, d));
        let targs = self.targs.clone();
        atomic
            && !self
                .cx
                .may_free_atomics(&targs, |cx, s| cx.scan_block(body, s))
    }

    /// The address `p` of an atomic's word, now that the other arguments are evaluated.
    pub(super) fn settled_atomic(&mut self, p: Operand) -> Operand {
        let Operand::Copy(at) = &p else { return p };
        let Some(i) = (self.held_atomics.iter()).position(|h| *at == Place::local(h.ptr)) else {
            return p;
        };
        let h = self.held_atomics.remove(i);
        let atomic = match h.part {
            Part::Field(index) => self.field_place(&h.base, h.base_ty, index),
            Part::Elem(index, ity, word) => {
                let arr = self.content(&h.base, h.base_ty);
                let done = word.map(|word| self.removed_word(&arr, (&index, ity), word, h.ptr));
                let elem = self.elem_place_checked(&arr, h.base_ty, index, ity);
                self.set_word(&elem, h.atomic_ty, h.ptr);
                if let Some(done) = done {
                    self.goto(done);
                    self.switch_to(done);
                }
                return p;
            }
        };
        self.set_word(&atomic, h.atomic_ty, h.ptr);
        p
    }

    /// `ptr` is the address of the word of the atomic at `atomic`.
    fn set_word(&mut self, atomic: &Place, ty: TyId, ptr: Local) {
        let cell = self.field_place(atomic, ty, 0);
        let word = self.addr(cell);
        self.assign(Place::local(ptr), Rvalue::Use(word));
    }

    /// Where the element at `index` is no longer in `arr`, `ptr` is the address of `word`, the copy
    /// of its word. Continues where it still is; the block returned follows both.
    fn removed_word(
        &mut self,
        arr: &Place,
        (index, ity): (&Operand, Ty),
        word: Local,
        ptr: Local,
    ) -> BlockId {
        let at = self.cast_to(index.clone(), ity, Ty::U64);
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        let there = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, at, len));
        let (still, gone, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(there, still, gone);
        self.switch_to(gone);
        let copy = self.addr(Place::local(word));
        self.assign(Place::local(ptr), Rvalue::Use(copy));
        self.goto(done);
        self.switch_to(still);
        done
    }
}

/// Is `e` a path from a variable by fields and elements alone? The type of each part of it says
/// that it holds what the path leads to, which a class it is cast from may not.
fn typed_path(e: &hir::Expr) -> bool {
    match &e.kind {
        K::Local(..) | K::Global(_) => true,
        K::Field { base, .. } | K::Index { base, .. } | K::UnwrapSome(base, _) => typed_path(base),
        _ => false,
    }
}

impl Cx<'_> {
    /// May the code `scan` goes over, in a function with the type arguments `targs`, free or move
    /// an `Atomic` that is there before: does it, or a function it calls, assign or resize
    /// something that holds one, or run code that isn't known?
    fn may_free_atomics(
        &mut self,
        targs: &[TyId],
        scan: impl FnOnce(&mut Self, &mut Scan),
    ) -> bool {
        if self.has_proxies() {
            return true;
        }
        let ask = |targs: Vec<TyId>| {
            let mut s = Scan::of_callee(targs);
            s.atomics = Some(false);
            s
        };
        let mut s = ask(targs.to_vec());
        scan(self, &mut s);
        if s.opaque || s.unknown || s.ends || s.params != 0 {
            return true;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![s];
        while let Some(s) = work.pop() {
            if s.atomics == Some(true) {
                return true;
            }
            for call in s.calls {
                let id = self.callee_id(call.def, &call.targs);
                if !seen.insert(id) {
                    continue;
                }
                // What a known callee runs is known in full (callee_stores.rs).
                if self.stores_of(id).is_none_or(|s| s.unknown() || s.ends()) {
                    return true;
                }
                let Some((def, targs)) = self.code_of(call.def, call.targs) else {
                    return true;
                };
                self.note_reader(super::kept::About::Body(def));
                if let hir::Def::Fn(f) = self.hir.def(def) {
                    self.look_for_calls(f.span.file);
                    let mut s = ask(targs);
                    self.scan_block(&f.body.block, &mut s);
                    work.push(s);
                }
            }
        }
        false
    }

    /// Does `e` itself, in code with the type arguments `targs`, assign, move out or resize
    /// something that holds an `Atomic`?
    pub(super) fn changes_atomics_holder(&mut self, e: &hir::Expr, targs: &[TyId]) -> bool {
        let of: Vec<TyId> = match &e.kind {
            K::Assign { place, .. } | K::CompoundAssign { place, .. } => vec![place.ty],
            K::Field {
                mode: UseMode::Move,
                ..
            }
            | K::UnwrapSome(_, UseMode::Move)
            | K::UnwrapVariant {
                mode: UseMode::Move,
                ..
            } => vec![e.ty],
            K::Call {
                callee: Callee::Intrinsic(i),
                args,
            } if !super::quiet::pure_intrinsic(*i) && !atomic_op(*i) => {
                args.iter().map(|a| a.ty).collect()
            }
            _ => return false,
        };
        of.into_iter().any(|t| {
            let t = self.subst(t, targs);
            self.holds_atomic(t, &mut FxHashSet::default())
        })
    }

    /// Is `i` an operation on the word of an `Atomic` that holds a number or a `boolean`, given
    /// `args`? It changes that word alone.
    pub(super) fn number_atomic(
        &mut self,
        i: Intrinsic,
        args: &[hir::Expr],
        targs: &[TyId],
    ) -> bool {
        let (true, [a, ..]) = (atomic_op(i), args) else {
            return false;
        };
        let t = self.subst(a.ty, targs);
        self.atomic_number(t).is_some()
    }

    /// The type of the number or `boolean` an `Atomic` of type `t` holds.
    fn atomic_number(&self, t: TyId) -> Option<TyId> {
        let TyKind::Adt(_, of) = self.kind(t) else {
            return None;
        };
        let [x] = of[..] else {
            return None;
        };
        matches!(
            self.kind(x),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
        )
        .then_some(x)
    }
}

/// Is `i` an operation on an `Atomic` it is given?
fn atomic_op(i: Intrinsic) -> bool {
    use Intrinsic as I;
    matches!(
        i,
        I::AtomicLoad | I::AtomicStore | I::AtomicRmw | I::AtomicCas | I::AtomicCasWeak
    )
}
