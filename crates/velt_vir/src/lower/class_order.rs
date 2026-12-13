//! The key order a class object carries (velt_sema `key_order::ordered_classes`). Node's
//! object has no property for a field its class only declares (`declare x?: T`, a bodyless
//! `m?(): R`) until the program assigns one, `undefined` or not, and then lists it after the keys
//! it has. The fields a class defines are its keys from the moment its constructor's `super(...)`
//! returns (the root's: from the start), in declaration order. The objects of a hierarchy with a
//! declared field hold a word right after their header that says which declared fields are there
//! and in what order the keys came; every other class keeps its layout.
//!
//! The word has a 4-bit rank slot per class below the root that defines fields and per declared
//! field ([`ClassSlots`], velt_sema `key_order::class_order_slots`), in the hierarchy's order, so
//! a base class's slots are its subclasses' first ones; bits 0..4 count the ranks given. A
//! declared field is there while its rank is not 0 (its presence); an assignment that finds it 0
//! gives it the next rank (`FnLower::order_written`), and a `delete` takes it back, the later
//! ranks moving down. A class's defined fields get theirs when its constructor's `super(...)`
//! returns, only if a declared field was assigned before (else they come right after the root's,
//! where a rank of 0 lists them). The keys are listed as: the root's defined fields, the other
//! classes' defined fields without a rank, then by rank. A new object is zeroed, so its word
//! says: no declared field, the classes' fields in declaration order. The number of fields plays
//! no part.

use rustc_hash::FxHashSet;
use velt_sema::hir::{DefId, TyId, TyKind};
use velt_sema::key_order::ordered_classes;

use super::{cint, Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// Where the keys of an object of a class with an order word come (module docs).
pub(super) struct ClassSlots {
    /// The fields the root class defines: always the first keys.
    pub first: Vec<u32>,
    /// Per rank slot, in slot order: its fields (those a class below the root defines, or one
    /// declared field) and whether it is a declared field's.
    pub slots: Vec<(Vec<u32>, bool)>,
}

impl ClassSlots {
    /// The slot of declared field `index`.
    fn of_declared(&self, index: u32) -> Option<usize> {
        (self.slots.iter()).position(|(fs, declared)| *declared && fs[0] == index)
    }
}

/// The shift of slot `s`'s rank in the word.
fn shift(s: usize) -> u32 {
    4 + 4 * s as u32
}

impl Cx<'_> {
    /// Do the objects of class `d` carry their own key order (module docs)?
    pub(super) fn class_order(&mut self, d: DefId) -> bool {
        self.ordered_classes().contains(&d)
    }

    /// The classes whose objects carry their own key order (built once).
    pub(super) fn ordered_classes(&mut self) -> &FxHashSet<DefId> {
        let hir = self.hir;
        self.lay.ordered.get_or_insert_with(|| ordered_classes(hir))
    }

    /// The VIR field index of the key order word of an object of class `d`, if it has one: right
    /// after the vtable pointer.
    pub(super) fn class_order_slot(&mut self, d: DefId) -> Option<u32> {
        self.class_order(d).then(|| self.has_header(d) as u32)
    }

    /// The rank slots of class type `t` (module docs), when its objects carry a word.
    pub(super) fn class_slots(&mut self, t: TyId) -> Option<ClassSlots> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        if !self.is_class(t) || !self.class_order(d) {
            return None;
        }
        let mut chain = vec![d];
        let mut base = self.adt_def(d).base;
        while let Some(b) = base {
            let TyKind::Adt(bd, _) = self.kind(b) else {
                break;
            };
            chain.push(bd);
            base = self.adt_def(bd).base;
        }
        chain.reverse();
        let declared: Vec<bool> = (self.adt_def(d).fields.iter())
            .map(|f| f.declared_only)
            .collect();
        let mut out = ClassSlots {
            first: vec![],
            slots: vec![],
        };
        let mut start = 0;
        for (k, c) in chain.into_iter().enumerate() {
            let end = self.adt_def(c).fields.len().min(declared.len());
            let range = start..end.max(start);
            let defined: Vec<u32> = (range.clone())
                .filter(|&i| !declared[i])
                .map(|i| i as u32)
                .collect();
            match k {
                0 => out.first = defined,
                _ if !defined.is_empty() => out.slots.push((defined, false)),
                _ => {}
            }
            for i in range.filter(|&i| declared[i]) {
                out.slots.push((vec![i as u32], true));
            }
            start = end.max(start);
        }
        Some(out)
    }
}

impl FnLower<'_, '_> {
    /// The order word of the class object at `vp` (of `ty`), when its class carries one.
    pub(super) fn class_word_place(&mut self, vp: &Place, ty: TyId) -> Option<Place> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        let slot = self
            .cx
            .class_order_slot(d)
            .filter(|_| self.cx.is_class(ty))?;
        if self.cx.proxiable(ty) {
            self.proxy_guard(vp);
        }
        let obj = self.cx.obj_agg(ty);
        let base = self.retained_hop(vp, ty);
        let p = super::operand::proj(&base, Proj::Deref(Ty::Agg(obj)));
        Some(super::operand::proj(&p, Proj::Field(slot)))
    }

    /// The word beside field place `fp` (a field of a class object of `ty`): the same object's
    /// word, when its class carries one.
    fn word_beside(&mut self, fp: &Place, ty: TyId) -> Option<Place> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        let slot = self
            .cx
            .class_order_slot(d)
            .filter(|_| self.cx.is_class(ty))?;
        let mut wp = fp.clone();
        match wp.proj.last_mut() {
            Some(Proj::Field(x)) => *x = slot,
            _ => return None,
        }
        Some(wp)
    }

    /// The rank (`u64`) slot `s` of word `w` holds.
    fn rank(&mut self, w: &Operand, s: usize) -> Operand {
        let sh = cint(shift(s).into(), Ty::U64);
        let x = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, w.clone(), sh));
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, x, cint(15, Ty::U64)))
    }

    /// The declared field `index` of a class object of `ty` is there (`bool`): its rank is not 0.
    /// `fp` is the field's place. `None` for a field that is no declared field of a class with a
    /// word.
    pub(super) fn class_present(&mut self, fp: &Place, ty: TyId, index: u32) -> Option<Operand> {
        let s = self.cx.class_slots(ty)?.of_declared(index)?;
        let wp = self.word_beside(fp, ty)?;
        let w = Operand::Copy(wp);
        let r = self.rank(&w, s);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, r, cint(0, Ty::U64))))
    }

    /// Slot `s` of the word at `wp` takes the next rank: `w + 1 + ((w & 15) + 1 << shift)`.
    fn give_rank(&mut self, wp: &Place, s: usize) {
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp.clone())));
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, w.clone(), cint(15, Ty::U64)),
        );
        let r = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, n, cint(1, Ty::U64)));
        let sh = cint(shift(s).into(), Ty::U64);
        let at = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, r, sh));
        let w1 = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, w, cint(1, Ty::U64)));
        let w2 = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, w1, at));
        self.assign(wp.clone(), Rvalue::Use(w2));
    }

    /// After a write of declared field `index` (at `fp`) of a class object of `ty`, which found
    /// it absent (`was` false): its rank (module docs).
    pub(super) fn class_order_written(&mut self, fp: &Place, ty: TyId, index: u32) {
        let Some(s) = self.cx.class_slots(ty).and_then(|c| c.of_declared(index)) else {
            return;
        };
        if let Some(wp) = self.word_beside(fp, ty) {
            self.give_rank(&wp, s);
        }
    }

    /// The declared field `index` (at `fp`) of a class object of `ty` is deleted: its rank goes
    /// back to 0, the later ones move down (module docs). Nothing for a field without a slot.
    pub(super) fn class_order_deleted(&mut self, fp: &Place, ty: TyId, index: u32) {
        let Some(c) = self.cx.class_slots(ty) else {
            return;
        };
        let Some(s) = c.of_declared(index) else {
            return;
        };
        let Some(wp) = self.word_beside(fp, ty) else {
            return;
        };
        let w0 = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp.clone())));
        let r = self.rank(&w0, s);
        let (gone, done) = (self.new_block(), self.new_block());
        let had = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, r.clone(), cint(0, Ty::U64)),
        );
        self.branch(had, gone, done);
        self.switch_to(gone);
        let mut w = w0.clone();
        for t in (0..c.slots.len()).filter(|&t| t != s) {
            let x = self.rank(&w0, t);
            let later = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Gt, x, r.clone()));
            let one = self.rvalue_temp(Ty::U64, Rvalue::Cast(later, Ty::U64));
            let step = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Shl, one, cint(shift(t).into(), Ty::U64)),
            );
            w = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, w, step));
        }
        let mask = !(15u64 << shift(s));
        w = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, w, cint(mask.into(), Ty::U64)),
        );
        w = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, w, cint(1, Ty::U64)));
        self.assign(wp, Rvalue::Use(w));
        self.goto(done);
        self.switch_to(done);
    }

    /// Once the base constructor of the object `obj` points to (of class `ty`) has run: the
    /// classes whose fields start at `from` or later define theirs now. They take ranks only when
    /// a declared field was assigned before (module docs).
    pub(super) fn class_order_after_base(&mut self, obj: &Place, ty: TyId, from: usize) {
        let Some(c) = self.cx.class_slots(ty) else {
            return;
        };
        let later: Vec<usize> = (c.slots.iter().enumerate())
            .filter(|(_, (fs, declared))| !declared && fs[0] as usize >= from)
            .map(|(s, _)| s)
            .collect();
        if later.is_empty() {
            return;
        }
        let Some(wp) = self.class_word_place(obj, ty) else {
            return;
        };
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp.clone())));
        let n = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(15, Ty::U64)));
        let any = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, n, cint(0, Ty::U64)));
        let (rank, done) = (self.new_block(), self.new_block());
        self.branch(any, rank, done);
        self.switch_to(rank);
        for s in later {
            self.give_rank(&wp, s);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// Calls `body` with each of `items` (a field index and what the caller needs of it) in the
    /// order the class object whose word is at `wp` (of `ty`) lists its keys (module docs); a
    /// declared field only while it is there.
    pub(super) fn class_each_key<T>(
        &mut self,
        wp: Place,
        ty: TyId,
        items: &[&(u32, T)],
        body: &mut impl FnMut(&mut Self, &T),
    ) {
        let Some(c) = self.cx.class_slots(ty) else {
            return;
        };
        let emit = |lw: &mut Self, fields: &[u32], body: &mut dyn FnMut(&mut Self, &T)| {
            for f in fields {
                for (_, t) in items.iter().map(|x| (&x.0, &x.1)).filter(|(i, _)| *i == f) {
                    body(lw, t);
                }
            }
        };
        let w = self.temp(Ty::U64);
        self.assign(Place::local(w), Rvalue::Use(Operand::Copy(wp)));
        let wv = Operand::Copy(Place::local(w));
        emit(self, &c.first, body);
        // The classes' defined fields without a rank.
        for (s, (fields, declared)) in c.slots.iter().enumerate() {
            if *declared {
                continue;
            }
            let r = self.rank(&wv, s);
            let none = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, r, cint(0, Ty::U64)));
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(none, yes, next);
            self.switch_to(yes);
            emit(self, fields, body);
            self.goto(next);
            self.switch_to(next);
        }
        // Then by rank: the slot holding rank `k + 1`.
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, wv.clone(), cint(15, Ty::U64)),
        );
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, n, |lw, kv| {
            let want = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, kv, cint(1, Ty::U64)));
            for (s, (fields, _)) in c.slots.iter().enumerate() {
                let r = lw.rank(&wv, s);
                let hit = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, r, want.clone()));
                let (yes, next) = (lw.new_block(), lw.new_block());
                lw.branch(hit, yes, next);
                lw.switch_to(yes);
                emit(lw, fields, body);
                lw.goto(next);
                lw.switch_to(next);
            }
        });
    }

    /// The field index (`u64`) of the `k`-th of the fields `listed` the class object at `vp` (of
    /// `ty`) has, in the order it lists its keys (module docs); the number of fields of `ty` past
    /// the last. `None` for a class without a word.
    pub(super) fn class_listed_field_at(
        &mut self,
        vp: &Place,
        ty: TyId,
        listed: &[u32],
        k: Operand,
    ) -> Option<Operand> {
        let wp = self.class_word_place(vp, ty)?;
        let n = self.cx.adt_field_tys(ty).len();
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(cint(n as i128, Ty::U64)));
        let seen = self.temp(Ty::U64);
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        let items: Vec<(u32, u32)> = listed.iter().map(|&i| (i, i)).collect();
        let refs: Vec<&(u32, u32)> = items.iter().collect();
        let count = |lw: &mut Self, i: u32| {
            let sv = Operand::Copy(Place::local(seen));
            let hit = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, sv.clone(), k.clone()));
            let (take, more) = (lw.new_block(), lw.new_block());
            lw.branch(hit, take, more);
            lw.switch_to(take);
            lw.assign(Place::local(out), Rvalue::Use(cint(i.into(), Ty::U64)));
            lw.goto(more);
            lw.switch_to(more);
            let s1 = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, sv, cint(1, Ty::U64)));
            lw.assign(Place::local(seen), Rvalue::Use(s1));
        };
        // The keys it has, then the declared fields it lacks, which the callers test as they
        // test any field that may be absent: every field once.
        let wv = Operand::Copy(wp.clone());
        self.class_each_key(wp, ty, &refs, &mut |lw, &i| count(lw, i));
        let slots = self.cx.class_slots(ty).map(|c| c.slots).unwrap_or_default();
        for (s, (fields, declared)) in slots.iter().enumerate() {
            if !declared || !listed.contains(&fields[0]) {
                continue;
            }
            let r = self.rank(&wv, s);
            let none = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, r, cint(0, Ty::U64)));
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(none, yes, next);
            self.switch_to(yes);
            count(self, fields[0]);
            self.goto(next);
            self.switch_to(next);
        }
        Some(Operand::Copy(Place::local(out)))
    }

    /// `KeyOrderWord` of `x` and `k` (generated code's `__keyOrder(v, k)`): the index (`u64`) of
    /// the field of `x`'s `k`-th key, the number of its fields past the last; a class object's by
    /// its word (module docs), another's in declaration order.
    pub(super) fn key_order_at(
        &mut self,
        x: &velt_sema::hir::Expr,
        k: &velt_sema::hir::Expr,
    ) -> Operand {
        let t = self.sub(x.ty);
        let n = self.cx.adt_field_tys(t).len();
        let xp = self.place_expr(x);
        let kv = self.expr(k);
        if self.dead() {
            return cint(0, Ty::U64);
        }
        let all: Vec<u32> = (0..n as u32).collect();
        if let Some(f) = self.class_listed_field_at(&xp, t, &all, kv.clone()) {
            return f;
        }
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(cint(n as i128, Ty::U64)));
        let lt = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Lt, kv.clone(), cint(n as i128, Ty::U64)),
        );
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(lt, yes, done);
        self.switch_to(yes);
        self.assign(Place::local(out), Rvalue::Use(kv));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(out))
    }
}
