//! The key order an object of a per-object type carries (velt_sema `key_order`, #1593): a `u64`
//! after its presence flags (`Cx::order_slot`). Bits 0..4 hold the number of fields `n`; nibble
//! `k` (bits `4 + 4k`) the field index of the `k`-th key. The word lists every field of the type
//! once, the keys the object was made with first; a field that is absent stays in it, and the
//! readers skip it as they skip an absent field of any type. A write that makes an absent field
//! present moves its index last ([`FnLower::order_written`]), as JavaScript adds the key again.

use velt_sema::hir::{self, TyId, TyKind};

use super::extra_lists::LateWrite;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// What [`FnLower::order_written`] needs after a write of an optional field: for its place among
/// the type's keys, and among those the object has that its type lacks (extra_lists.rs).
pub(super) struct OrderWrite {
    word: Option<WordWrite>,
    late: Option<LateWrite>,
}

/// The object's word (for a class object, the field's place and the class: class_order.rs),
/// whether the field was present before the write, the field's index.
struct WordWrite {
    wp: Place,
    was: Operand,
    index: u32,
    class: Option<TyId>,
}

/// The word of an object whose keys come in the order `fields` (every field index of its type
/// once, `fields.len() <= 15`).
pub(super) fn order_word(fields: &[u32]) -> u64 {
    let mut w = fields.len() as u64;
    for (k, &i) in fields.iter().enumerate() {
        w |= u64::from(i) << (4 + 4 * k);
    }
    w
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The key order word of the value at `vp` of type `ty`, when its type's order is each
    /// object's own.
    /// A class object's word is of another kind (class_order.rs): `None`.
    pub(super) fn order_place(&mut self, vp: &Place, ty: TyId) -> Option<Place> {
        if self.cx.is_class(ty) {
            return None;
        }
        let slot = self.cx.order_slot(ty)?;
        // As `field_place` reads a field: never through a `Proxy`.
        if self.cx.proxiable(ty) {
            self.proxy_guard(vp);
        }
        let value = self.content(vp, ty);
        Some(proj(&value, Proj::Field(slot)))
    }

    /// The word of a new object of `ty` that lists its keys in the order `written` (field
    /// indices), the fields it leaves out after them in declaration order: `None` when `ty`'s
    /// order is not each object's own.
    pub(super) fn order_operand(&mut self, ty: TyId, written: Option<&[u32]>) -> Option<Operand> {
        if self.cx.is_class(ty) {
            return None;
        }
        self.cx.order_slot(ty)?;
        let n = self.cx.adt_field_tys(ty).len() as u32;
        let mut fields: Vec<u32> = written.map(<[u32]>::to_vec).unwrap_or_default();
        fields.retain(|&i| i < n);
        fields.extend((0..n).filter(|i| !fields.contains(i)).collect::<Vec<_>>());
        Some(cint(order_word(&fields) as i128, Ty::U64))
    }

    /// Is `e` the temporary a spread literal or a copy is finished in: an object just made, which
    /// nothing else holds?
    pub(super) fn spread_result(&self, e: &hir::Expr) -> bool {
        let hir::ExprKind::Local(l, _) = e.kind else {
            return false;
        };
        let name = (self.info.get(l.0 as usize))
            .and_then(|i| i.vir)
            .and_then(|v| self.locals.get(v.0 as usize))
            .and_then(|d| d.name.as_deref());
        name == Some(velt_sema::key_order::SPREAD_RESULT)
    }

    /// [`Self::order_before_write`] of the assignment of the HIR `place` (at VIR place `p`): an
    /// optional field that becomes present goes last in an object's own key order.
    pub(super) fn order_before_assign(
        &mut self,
        place: &hir::Expr,
        p: &Place,
    ) -> Option<OrderWrite> {
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return None;
        };
        // A spread literal's own writes: its word already places the keys (spread_word.rs).
        if self.spread_result(base) {
            return None;
        }
        let bt = self.sub(base.ty);
        self.order_before_write(p, bt, *index)
    }

    /// Before a write of field `index` (at `fp`) of a value of `ty`: what [`Self::order_written`]
    /// needs after it, when the field is optional and each object of `ty` has an order of its own.
    pub(super) fn order_before_write(
        &mut self,
        fp: &Place,
        ty: TyId,
        index: u32,
    ) -> Option<OrderWrite> {
        let word = self.word_before_write(fp, ty, index);
        let late = match self.cx.in_generated_code() {
            true => None,
            false => self.late_before_write(fp, ty, index),
        };
        (word.is_some() || late.is_some()).then_some(OrderWrite { word, late })
    }

    /// When the object carries its own key order, the word's place and whether the field is
    /// present now.
    fn word_before_write(&mut self, fp: &Place, ty: TyId, index: u32) -> Option<WordWrite> {
        // A class's declared field: whether it was there is its presence (class_order.rs).
        if self.cx.is_class(ty) {
            let present = self.class_present(fp, ty, index)?;
            let was = self.rvalue_temp(Ty::Bool, Rvalue::Use(present));
            let (wp, class) = (fp.clone(), Some(ty));
            return Some(WordWrite {
                wp,
                was,
                index,
                class,
            });
        }
        let slot = self.cx.order_slot(ty)?;
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        if self.cx.in_generated_code() {
            return None;
        }
        let f = self.cx.adt_def(d).fields.get(index as usize)?;
        if !f.optional || f.cell {
            return None;
        }
        let mut wp = fp.clone();
        match wp.proj.last_mut() {
            Some(Proj::Field(x)) => *x = slot,
            _ => return None,
        }
        let t = self.cx.member_ty(ty, index);
        let present = self.field_present(fp, ty, index, t);
        let was = self.rvalue_temp(Ty::Bool, Rvalue::Use(present));
        Some(WordWrite {
            wp,
            was,
            index,
            class: None,
        })
    }

    /// After a write that made a field present ([`Self::order_before_write`]): when it was
    /// absent, its index moves last in the object's word (module docs); a class object's field
    /// takes the next rank (class_order.rs).
    pub(super) fn order_written(&mut self, before: Option<OrderWrite>) {
        let Some(OrderWrite { word, late }) = before else {
            return;
        };
        if let Some(late) = late {
            self.late_written(late);
        }
        if let Some(word) = word {
            self.word_written(word);
        }
    }

    fn word_written(&mut self, before: WordWrite) {
        let WordWrite {
            wp,
            was,
            index,
            class,
        } = before;
        if let Some(ty) = class {
            let (give, done) = (self.new_block(), self.new_block());
            self.branch(was, done, give);
            self.switch_to(give);
            self.class_order_written(&wp, ty, index);
            self.goto(done);
            self.switch_to(done);
            return;
        }
        let (check, moved, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(was, done, check);
        // Already the last key (a literal that left the field out lists it after the others):
        // nothing moves. The last nibble is at bits `4n`.
        self.switch_to(check);
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp.clone())));
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, w.clone(), cint(15, Ty::U64)),
        );
        let at = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, n, cint(2, Ty::U64)));
        let x = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, w, at));
        let last = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, x, cint(15, Ty::U64)));
        let i = cint(i128::from(index), Ty::U64);
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, last, i));
        self.branch(same, done, moved);
        self.switch_to(moved);
        let f = self.cx.func(super::work::Work::KeyOrderMove);
        let w = Operand::Copy(wp.clone());
        let out = self.temp(Ty::U64);
        let i = cint(i128::from(index), Ty::U64);
        self.call(
            vir::Callee::Func(f),
            vec![w, i],
            Some(Place::local(out)),
            false,
        );
        self.assign(wp, Rvalue::Use(Operand::Copy(Place::local(out))));
        self.goto(done);
        self.switch_to(done);
    }

    /// `(w: u64, i: u64) -> u64`: key order word `w` with field index `i` moved last (module
    /// docs).
    pub(in crate::lower) fn build_key_order_move(cx: &'c mut super::Cx<'h>) -> vir::Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let w = lw.new_local(Ty::U64, Some("w".into()));
        let i = lw.new_local(Ty::U64, Some("i".into()));
        let (wv, iv) = (
            Operand::Copy(Place::local(w)),
            Operand::Copy(Place::local(i)),
        );
        let w = lw.moved_last(wv, iv);
        lw.terminate(Terminator::Return(w));
        let mut f = lw.finish("_Gkey_order_move".into(), vec![Ty::U64, Ty::U64], Ty::U64);
        f.inline = vir::Inline::Never;
        f
    }

    /// Key order word `w` with field index `i` (which it lists) moved last, without a loop: the
    /// lowest nibble equal to `i` goes, those above it move down one, and `i` follows them.
    pub(super) fn moved_last(&mut self, w: Operand, i: Operand) -> Operand {
        const ONES: i128 = 0x1111_1111_1111_1111;
        const TOPS: i128 = 0x8888_8888_8888_8888;
        let mut op = |b, x: Operand, y: Operand| self.rvalue_temp(Ty::U64, Rvalue::Binary(b, x, y));
        let c = |v| cint(v, Ty::U64);
        // Zero where `w` lists `i`, the count's nibble never.
        let all = op(BinOp::Mul, i.clone(), c(ONES - 1));
        let x = op(BinOp::BitXor, w.clone(), all);
        let x = op(BinOp::BitOr, x, c(15));
        // The top bit of the lowest zero nibble, then the bits below that nibble.
        let less = op(BinOp::Sub, x.clone(), c(ONES));
        let not = op(BinOp::BitXor, x, c(i128::from(u64::MAX)));
        let zero = op(BinOp::BitAnd, less, not);
        let zero = op(BinOp::BitAnd, zero, c(TOPS));
        let neg = op(BinOp::Sub, c(0), zero.clone());
        let top = op(BinOp::BitAnd, zero, neg);
        let bit = op(BinOp::UShr, top, c(3));
        let below = op(BinOp::Sub, bit, c(1));
        let above = op(BinOp::BitXor, below.clone(), c(i128::from(u64::MAX)));
        let kept = op(BinOp::BitAnd, w.clone(), below);
        let down = op(BinOp::UShr, w.clone(), c(4));
        let down = op(BinOp::BitAnd, down, above);
        let rest = op(BinOp::BitOr, kept, down);
        // The last of the `n` keys is at bit `4n`.
        let n = op(BinOp::BitAnd, w, c(15));
        let at = op(BinOp::Shl, n, c(2));
        let last = op(BinOp::Shl, i, at);
        op(BinOp::BitOr, rest, last)
    }

    /// Nibble `k` (an operand) of key order word `w`: the field index of the `k`-th key.
    fn nibble(&mut self, w: &Operand, k: Operand) -> Operand {
        let four = cint(4, Ty::U64);
        let k4 = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, k, four.clone()));
        let sh = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, k4, four));
        let x = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, w.clone(), sh));
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, x, cint(15, Ty::U64)))
    }

    /// `out |= x << at; at += 4`.
    pub(super) fn or_nibble(&mut self, out: vir::Local, at: vir::Local, x: Operand) {
        let atv = Operand::Copy(Place::local(at));
        let shifted = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, x, atv.clone()));
        let o = Operand::Copy(Place::local(out));
        let v = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, o, shifted));
        self.assign(Place::local(out), Rvalue::Use(v));
        let next = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, atv, cint(4, Ty::U64)));
        self.assign(Place::local(at), Rvalue::Use(next));
    }

    /// Calls `body` with each of `items` (a field index and what the caller needs of it, in
    /// JavaScript's key order for the type), in the order the object at `vp` (of `ty`) lists
    /// its keys: when its type's order is each object's own, the string keys in the order of
    /// its word (a loop over it, one case per item), the array-index keys before them and the
    /// symbol keys after them as given; else all as given.
    pub(super) fn each_key_in_order<T>(
        &mut self,
        vp: &Place,
        ty: TyId,
        items: &[(u32, T)],
        mut body: impl FnMut(&mut Self, &T),
    ) {
        // A class object's word lists its keys its own way (class_order.rs).
        let class = self.class_word_place(vp, ty);
        let is_class = class.is_some();
        let Some(wp) = class.or_else(|| self.order_place(vp, ty)) else {
            for (_, t) in items {
                body(self, t);
            }
            return;
        };
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let groups: Vec<u8> = items.iter().map(|(i, _)| self.key_group(d, *i)).collect();
        for ((_, t), _) in items.iter().zip(&groups).filter(|(_, g)| **g == 0) {
            body(self, t);
        }
        let rest: Vec<&(u32, T)> = (items.iter().zip(&groups))
            .filter(|(_, g)| **g == 1)
            .map(|(x, _)| x)
            .collect();
        match is_class {
            true => self.class_each_key(wp, ty, &rest, &mut body),
            false if !rest.is_empty() => self.word_cases(wp, &rest, &mut body),
            false => {}
        }
        for ((_, t), _) in items.iter().zip(&groups).filter(|(_, g)| **g == 2) {
            body(self, t);
        }
    }

    /// Where field `i` of `d` comes among an object's keys: 0 for an array index (first, in the
    /// type's order), 1 for a string key (in the object's word), 2 for a symbol key (last).
    pub(super) fn key_group(&self, d: hir::DefId, i: u32) -> u8 {
        let name = &self.cx.adt_def(d).fields[i as usize].name;
        let prop = self.field_prop(d, name).unwrap_or_else(|| name.clone());
        match velt_sema::property_order::array_index(&prop) {
            Some(_) => 0,
            None if velt_sema::property_order::symbol_key(&prop).is_some() => 2,
            None => 1,
        }
    }

    /// The loop of [`Self::each_key_in_order`] over the word at `wp`: `body` of the item whose
    /// field index each nibble holds.
    fn word_cases<T>(
        &mut self,
        wp: Place,
        rest: &[&(u32, T)],
        body: &mut impl FnMut(&mut Self, &T),
    ) {
        let w = self.temp(Ty::U64);
        self.assign(Place::local(w), Rvalue::Use(Operand::Copy(wp)));
        let wv = Operand::Copy(Place::local(w));
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, wv.clone(), cint(15, Ty::U64)),
        );
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, n, |lw, kv| {
            let x = lw.nibble(&wv, kv);
            let next = lw.new_block();
            let cases: Vec<(i128, vir::BlockId)> = rest
                .iter()
                .map(|x| (i128::from(x.0), lw.new_block()))
                .collect();
            lw.terminate(Terminator::Switch {
                value: x,
                cases: cases.clone(),
                default: next,
            });
            for ((_, t), (_, b)) in rest.iter().map(|x| (&x.0, &x.1)).zip(cases) {
                lw.switch_to(b);
                body(lw, t);
                lw.goto(next);
            }
            lw.switch_to(next);
        });
    }
}

impl FnLower<'_, '_> {
    /// `KeyOrderWord`: the key order word of `x` (module docs); when its objects carry none, its
    /// type's order: the one its literals agree on (key_order.rs), else its declaration's.
    pub(super) fn key_order_word(&mut self, x: &velt_sema::hir::Expr) -> Operand {
        let t = self.sub(x.ty);
        if self.cx.order_slot(t).is_none() || self.cx.is_class(t) {
            let n = self.cx.adt_field_tys(t).len().min(15) as u32;
            let listed = match self.cx.kind(t) {
                TyKind::Adt(d, _) if !self.cx.is_class(t) => self.cx.key_order(d),
                _ => None,
            };
            let mut fields: Vec<u32> = listed.unwrap_or_default();
            fields.retain(|&i| i < n);
            fields.extend((0..n).filter(|i| !fields.contains(i)).collect::<Vec<_>>());
            return cint(order_word(&fields) as i128, Ty::U64);
        }
        let xp = self.place_expr(x);
        if self.dead() {
            return cint(0, Ty::U64);
        }
        let wp = self
            .order_place(&xp, t)
            .unwrap_or_else(|| super::ice("key order of a value"));
        self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp)))
    }

    /// `KeyOrderSet`: stores `w` as the key order word of `x` (module docs); nothing (`w`
    /// evaluated) when `x`'s type's objects carry none.
    pub(super) fn key_order_set(
        &mut self,
        x: &velt_sema::hir::Expr,
        w: &velt_sema::hir::Expr,
    ) -> Operand {
        let unit = Operand::Const(crate::vir::Const::Unit, Ty::Unit);
        let word = self.expr(w);
        let t = self.sub(x.ty);
        if self.dead() || self.cx.order_slot(t).is_none() || self.cx.is_class(t) {
            return unit;
        }
        let xp = self.place_expr(x);
        if self.dead() {
            return unit;
        }
        let wp = self
            .order_place(&xp, t)
            .unwrap_or_else(|| super::ice("key order of a value"));
        self.assign(wp, Rvalue::Use(word));
        unit
    }

    /// The field index (`u64`) of entry `k` of the object at `vp` (of `ty`) among the fields
    /// `listed` (field indices in JavaScript's key order for the type), when its type's order is
    /// each object's own: its array-index keys first, then its string keys in the order of its
    /// word. 16 (no field) past the last; `None` for a type whose order is the type's.
    pub(super) fn listed_field_at(
        &mut self,
        vp: &Place,
        ty: TyId,
        listed: &[u32],
        k: Operand,
    ) -> Option<Operand> {
        if self.cx.is_class(ty) {
            return self.class_listed_field_at(vp, ty, listed, k);
        }
        let wp = self.order_place(vp, ty)?;
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        let index_key = |lw: &Self, i: u32| {
            let name = &lw.cx.adt_def(d).fields[i as usize].name;
            let prop = lw.field_prop(d, name).unwrap_or_else(|| name.clone());
            velt_sema::property_order::array_index(&prop).is_some()
        };
        let first: Vec<u32> = (listed.iter().copied())
            .filter(|&i| index_key(self, i))
            .collect();
        let mask = (listed.iter())
            .filter(|&&i| !index_key(self, i))
            .fold(0u64, |m, &i| m | 1 << i);
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(cint(16, Ty::U64)));
        let n0 = cint(first.len() as i128, Ty::U64);
        let early = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, k.clone(), n0.clone()));
        let (fixed, word, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(early, fixed, word);
        // An array-index key: the type's order.
        self.switch_to(fixed);
        let cases: Vec<(i128, vir::BlockId)> = (0..first.len())
            .map(|j| (j as i128, self.new_block()))
            .collect();
        self.terminate(Terminator::Switch {
            value: k.clone(),
            cases: cases.clone(),
            default: done,
        });
        for (&f, (_, b)) in first.iter().zip(cases) {
            self.switch_to(b);
            self.assign(Place::local(out), Rvalue::Use(cint(i128::from(f), Ty::U64)));
            self.goto(done);
        }
        // A string key: the `k - n0`-th nibble of the word among the listed fields.
        self.switch_to(word);
        let want = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, k, n0));
        let w = self.temp(Ty::U64);
        self.assign(Place::local(w), Rvalue::Use(Operand::Copy(wp)));
        let wv = Operand::Copy(Place::local(w));
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, wv.clone(), cint(15, Ty::U64)),
        );
        let seen = self.temp(Ty::U64);
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        let j = self.temp(Ty::U64);
        self.assign(Place::local(j), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(j, n, |lw, jv| {
            let x = lw.nibble(&wv, jv);
            let m = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::UShr, cint(i128::from(mask), Ty::U64), x.clone()),
            );
            let bit = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, m, cint(1, Ty::U64)));
            let is = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)));
            let (yes, next) = (lw.new_block(), lw.new_block());
            lw.branch(is, yes, next);
            lw.switch_to(yes);
            let sv = Operand::Copy(Place::local(seen));
            let hit = lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, sv.clone(), want.clone()),
            );
            let (take, count) = (lw.new_block(), lw.new_block());
            lw.branch(hit, take, count);
            lw.switch_to(take);
            lw.assign(Place::local(out), Rvalue::Use(x));
            lw.goto(count);
            lw.switch_to(count);
            let more = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, sv, cint(1, Ty::U64)));
            lw.assign(Place::local(seen), Rvalue::Use(more));
            lw.goto(next);
            lw.switch_to(next);
        });
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(Place::local(out)))
    }
}

impl FnLower<'_, '_> {
    /// The word of an object of `ty` built from the members of the object an `any` holds
    /// (`data`, `desc`; any_object_fill.rs), when `ty`'s objects carry their own order: the
    /// fields in the order that object lists its keys (`Object.keys` through the descriptor), as
    /// Node keeps the object, then the ones it lacks in declaration order. `names`: `ty`'s
    /// fields. `src`: that object's type, whose keys glue is called directly.
    pub(super) fn fill_order_word(
        &mut self,
        (data, desc, src): (&Operand, &Operand, Option<TyId>),
        ty: TyId,
        names: &[String],
    ) -> Option<Operand> {
        if self.cx.is_class(ty) {
            return None;
        }
        self.cx.order_slot(ty)?;
        self.cx.note_any_keys();
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let kt = self.cx.ty(sa);
        let keys = Place::local(self.temp(kt));
        let ka = self.addr(keys.clone());
        let st = match src {
            Some(s) => {
                let g = super::glue::Glue::AnyKeys;
                self.direct_glue(g, s, vec![data.clone(), ka])
            }
            None => self.any_slot(
                desc.clone(),
                super::any_keys::SLOT_KEYS,
                vec![data.clone(), ka],
                vec![Ty::Ptr; 2],
            ),
        };
        // `out` gathers nibbles from bit 4 on, `at` is the next one's shift, `seen` the fields
        // placed.
        let (out, at, seen) = (self.temp(Ty::U64), self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(at), Rvalue::Use(cint(4, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        let ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st, cint(super::any_member::ST_OK, Ty::U8)),
        );
        let (listed, rest) = (self.new_block(), self.new_block());
        self.branch(ok, listed, rest);
        self.switch_to(listed);
        let arr = self.content(&keys, sa);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let j = self.temp(Ty::U64);
        self.assign(Place::local(j), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(j, len, |lw, jv| {
            let key = lw.elem_place(&arr, jv, str_);
            let next = lw.new_block();
            for (i, name) in names.iter().enumerate() {
                let lit = lw.str_lit(name);
                let (a, b) = (
                    lw.addr(key.clone()),
                    lw.operand_addr(lit, Ty::Agg(crate::vir::STR_AGG)),
                );
                let same = lw.str_eq(a, b);
                let (hit, miss) = (lw.new_block(), lw.new_block());
                lw.branch(same, hit, miss);
                lw.switch_to(hit);
                lw.or_nibble(out, at, cint(i as i128, Ty::U64));
                let sv = Operand::Copy(Place::local(seen));
                let bit = cint(1i128 << i, Ty::U64);
                let s = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, sv, bit));
                lw.assign(Place::local(seen), Rvalue::Use(s));
                lw.goto(next);
                lw.switch_to(miss);
            }
            lw.goto(next);
            lw.switch_to(next);
        });
        self.drop_glue(keys, sa);
        self.goto(rest);
        // The fields the object lacks, in declaration order.
        self.switch_to(rest);
        for i in 0..names.len() {
            let sv = Operand::Copy(Place::local(seen));
            let m = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, sv, cint(1i128 << i, Ty::U64)),
            );
            let missing =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, m, cint(0, Ty::U64)));
            let (add, next) = (self.new_block(), self.new_block());
            self.branch(missing, add, next);
            self.switch_to(add);
            self.or_nibble(out, at, cint(i as i128, Ty::U64));
            self.goto(next);
            self.switch_to(next);
        }
        let n = cint(names.len() as i128, Ty::U64);
        let o = Operand::Copy(Place::local(out));
        Some(self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, o, n)))
    }
}
