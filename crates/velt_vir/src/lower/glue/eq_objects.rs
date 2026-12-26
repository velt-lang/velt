//! Equality and hash of a union with members that may hold one object (`Animal | Dog`, a class
//! and an interface it implements, two interfaces; #5379). A conversion into the union picks the
//! member of the value's static type, so one `Dog` may be held as either; in JavaScript it is one
//! value. Two such values with different tags are equal when they hold one object, and the hash
//! agrees: such a member hashes its object without the member's tag. In every other union the
//! tags alone tell different members apart.
//!
//! A `struct` has no identity (same.rs): one next to an interface it implements stays a value of
//! its own member.

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The members of union `ty` that may hold an object another member holds, a flag per
    /// variant; empty when there are none.
    pub(super) fn shared_object_members(&mut self, ty: TyId) -> Vec<bool> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return vec![];
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let held: Vec<Option<TyId>> = (0..n).map(|v| self.object_member(ty, v)).collect();
        let mut flags = vec![false; held.len()];
        for i in 0..held.len() {
            for j in i + 1..held.len() {
                if let (Some(a), Some(b)) = (held[i], held[j]) {
                    if self.may_be_one_object(a, b) {
                        (flags[i], flags[j]) = (true, true);
                    }
                }
            }
        }
        match flags.contains(&true) {
            true => flags,
            false => vec![],
        }
    }

    /// The type of member `v` of union `ty` when it is a class, an object type or an interface
    /// value, which compares by identity.
    fn object_member(&mut self, ty: TyId, v: u32) -> Option<TyId> {
        let tys = self.cx.variant_tys(ty, v);
        let [t] = tys[..] else {
            return None;
        };
        if self.cx.is_dynamic(t) || self.cx.value_struct(t) || self.cx.c_struct(t) {
            return None;
        }
        match self.cx.kind(t) {
            TyKind::Dyn(..) if !self.cx.is_generic_fn_value(t) => Some(t),
            TyKind::Adt(d, _) if matches!(self.cx.hir.def(d), hir::Def::Adt(_)) => {
                (!self.is_bigint(t)).then_some(t)
            }
            _ => None,
        }
    }

    /// May one object be a value of both `a` and `b` (`object_member`s): one class inherits from
    /// the other, one is an interface the other may implement, or an object may be a view at both,
    /// whose tag the program writes (live_tags.rs)?
    fn may_be_one_object(&mut self, a: TyId, b: TyId) -> bool {
        let iface = |lw: &Self, t: TyId| match lw.cx.kind(t) {
            TyKind::Dyn(i, _) => Some(i),
            _ => None,
        };
        match (iface(self, a), iface(self, b)) {
            (Some(_), Some(_)) => true,
            (Some(i), None) => self.may_implement(b, i),
            (None, Some(i)) => self.may_implement(a, i),
            (None, None) => {
                self.cx.self_and_bases(a).contains(&b)
                    || self.cx.self_and_bases(b).contains(&a)
                    || self.viewed_as_both(a, b)
            }
        }
    }

    /// Does the class or object type `t`, a class it inherits from (whose `implements` it
    /// inherits too) or one that inherits from it implement `iface` (at any type arguments)?
    fn may_implement(&mut self, t: TyId, iface: hir::DefId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return false;
        };
        let impls = self.cx.impls_of(iface);
        impls.iter().any(|&i| {
            let of = self.cx.hir.imp(i).ty;
            match *self.cx.raw_kind(of) {
                TyKind::Adt(c, _) => self.inherits(c, d) || self.inherits(d, c),
                _ => false,
            }
        })
    }

    /// Is `d` the class `of`, or one that inherits from it (at any type arguments)?
    fn inherits(&self, d: hir::DefId, of: hir::DefId) -> bool {
        let mut cur = Some(d);
        while let Some(c) = cur {
            if c == of {
                return true;
            }
            cur = match self.cx.hir.def(c) {
                hir::Def::Adt(a) => a.base.and_then(|b| match *self.cx.raw_kind(b) {
                    TyKind::Adt(c, _) => Some(c),
                    _ => None,
                }),
                _ => None,
            };
        }
        false
    }

    /// Whether every member of union `ty` that may hold another's object (`shared`) keeps the
    /// pointer that is its identity in the first word after the tag: a counted object, or an
    /// interface value that is no adapter and holds no `struct`. Two such values are one object
    /// when those words are equal, whatever their tags. Records the identity comparison.
    fn object_words(&mut self, ty: TyId, shared: &[bool]) -> bool {
        for v in (0..shared.len()).filter(|&v| shared[v]) {
            let Some(t) = self.object_member(ty, v as u32) else {
                return false;
            };
            self.cx.note_identity(t);
            let word = match self.cx.kind(t) {
                TyKind::Dyn(..) => !self.cx.has_adapters() && !self.cx.holds_values(t),
                // A view of a nothing is the nothing it views (any_view.rs).
                _ => self.cx.ty(t) == Ty::Ptr && !self.holds_view(t),
            };
            if !word {
                return false;
            }
        }
        true
    }

    /// The first word after the tag of the union value of type `ty` at `p`, which its member `v`
    /// holds as a pointer (`object_words`).
    fn object_word(&mut self, p: &Place, ty: TyId, v: usize) -> Operand {
        let view = self.cx.view(ty, v as u32);
        let mut word = proj(&proj(p, Proj::Cast(view)), Proj::Field(1));
        let t = self.object_member(ty, v as u32);
        if t.is_some_and(|t| matches!(self.cx.kind(t), TyKind::Dyn(..))) {
            word = proj(&word, Proj::Field(0));
        }
        Operand::Copy(word)
    }

    /// Whether two values of union `ty` are equal, where the pointers alone tell: every member
    /// may hold another's object (`Animal | Dog`), in its first word (Bool operand).
    pub(super) fn all_objects_eq(&mut self, a: &Place, b: &Place, ty: TyId) -> Option<Operand> {
        let shared = self.shared_object_members(ty);
        if shared.is_empty() || shared.contains(&false) || !self.object_words(ty, &shared) {
            return None;
        }
        let (x, y) = (self.object_word(a, ty, 0), self.object_word(b, ty, 0));
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y)))
    }

    /// Is the member the value of a union at `p` holds one of `shared` (Bool operand)? Its tag
    /// as an index into a mask.
    fn holds_shared(&mut self, p: &Place, shared: &[bool]) -> Operand {
        let mask = (shared.iter().enumerate())
            .filter(|(_, s)| **s)
            .fold(0i128, |m, (v, _)| m | 1 << v);
        let tag = self.cast_to(Operand::Copy(proj(p, Proj::Field(0))), Ty::U32, Ty::U64);
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::UShr, cint(mask, Ty::U64), tag),
        );
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, bit, cint(1, Ty::U64)),
        );
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)))
    }

    /// Whether two values of union `ty` that hold different members (their tags differ) hold one
    /// object (Bool operand).
    pub(super) fn objects_eq(&mut self, a: &Place, b: &Place, ty: TyId) -> Operand {
        let shared = self.shared_object_members(ty);
        if shared.len() <= 64 && self.object_words(ty, &shared) {
            // Both hold a pointer there: only then are the words read.
            let r = self.temp(Ty::Bool);
            let no = Operand::Const(Const::Bool(false), Ty::Bool);
            self.assign(Place::local(r), Rvalue::Use(no));
            let done = self.new_block();
            let holds = self.holds_shared(a, &shared);
            self.when(holds, done);
            let holds = self.holds_shared(b, &shared);
            self.when(holds, done);
            let v = shared.iter().position(|&s| s).unwrap_or(0);
            let (x, y) = (self.object_word(a, ty, v), self.object_word(b, ty, v));
            self.assign(Place::local(r), Rvalue::Binary(BinOp::Eq, x, y));
            self.goto(done);
            self.switch_to(done);
            return Operand::Copy(Place::local(r));
        }
        let r = self.temp(Ty::Bool);
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        self.assign(Place::local(r), Rvalue::Use(no));
        let b = b.clone();
        self.for_each_variant(a, ty, |lw, v, parts| {
            let Some(ta) = lw.object_member(ty, v) else {
                return;
            };
            let Some((x, _)) = parts.first().cloned() else {
                return;
            };
            lw.for_each_variant(&b, ty, |lw, w, parts| {
                let Some(tb) = lw.object_member(ty, w).filter(|_| w != v) else {
                    return;
                };
                let Some((y, _)) = parts.first().cloned() else {
                    return;
                };
                if lw.may_be_one_object(ta, tb) {
                    let e = lw.one_object((&x, ta), (&y, tb));
                    lw.assign(Place::local(r), Rvalue::Use(e));
                }
            });
        });
        Operand::Copy(Place::local(r))
    }

    /// Do the values at two places, of two types of `may_be_one_object`, hold one object?
    fn one_object(&mut self, (x, tx): (&Place, TyId), (y, ty): (&Place, TyId)) -> Operand {
        let (x, px) = self.object_pointer(x, tx);
        let (y, py) = self.object_pointer(y, ty);
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, px, py));
        let dyns = [tx, ty].map(|t| matches!(self.cx.kind(t), TyKind::Dyn(..)));
        match dyns == [true, true] {
            // Two interface values may hold `struct`s, which compare by content.
            true => {
                let t = if self.cx.holds_values(tx) { tx } else { ty };
                self.dyn_values_same(&x, &y, t, same)
            }
            false => same,
        }
    }

    /// The pointer that is the identity of the object of type `t` at `p`, as `same_values`
    /// compares it, and the place it was read from (an interface value's behind its adapters).
    fn object_pointer(&mut self, p: &Place, t: TyId) -> (Place, Operand) {
        self.cx.note_identity(t);
        if matches!(self.cx.kind(t), TyKind::Dyn(..)) {
            let p = self.through_adapters(p, t);
            let data = Operand::Copy(proj(&p, Proj::Field(0)));
            return (p, data);
        }
        let ptr = match self.cx.ty(t) {
            Ty::Ptr => Operand::Copy(p.clone()),
            _ => self.addr(p.clone()),
        };
        (p.clone(), ptr)
    }
}
