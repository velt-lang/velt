//! The string keys of an object that carries its own key order (key_order_word.rs, #4525), as
//! `Object.keys` and `for...in` list them: one loop over the object's word that reads each key's
//! string from a table, with no branch per key. The table is read-only data with two `u64`s per
//! field index, the key's offset in one block of all the names and the second word of a string
//! literal ([`super::strings::str_w1`]); a string read from it is the literal `str_lit` makes of
//! that name (never freed). Every nibble's string is stored at the array's length, and the length
//! grows by the nibble's bit of a mask of the keys the object has now: a field that is absent, or
//! not a string key, is written over by the next key or left past the length.

use velt_sema::hir::TyId;

use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// Appends the string keys `keys` (field index, name, may be absent; JavaScript's order for
    /// the type) of the object at `vp` (of `ty`, its word at `wp`) to `arr` (of `string`s,
    /// `str_`), in the order of the word (module docs).
    pub(super) fn push_word_keys(
        &mut self,
        wp: &Place,
        vp: &Place,
        ty: TyId,
        keys: &[&(u32, String, bool)],
        (arr, str_): (&Place, TyId),
    ) {
        if keys.is_empty() {
            return;
        }
        let n = self.cx.adt_field_tys(ty).len().min(15);
        // The table and the names (module docs): an entry for each nibble value, zeros for a
        // field that is no key here.
        let mut names = Vec::new();
        let mut table = vec![0u8; 16 * 16];
        let mut fixed = 0u64;
        for (index, name, optional) in keys.iter().map(|k| (k.0 as usize, &k.1, k.2)) {
            if index >= n {
                continue;
            }
            let entry = &mut table[16 * index..16 * index + 16];
            entry[..8].copy_from_slice(&(names.len() as u64).to_le_bytes());
            entry[8..].copy_from_slice(&super::strings::str_w1(name).to_le_bytes());
            names.extend_from_slice(name.as_bytes());
            if !optional {
                fixed |= 1 << index;
            }
        }
        if names.is_empty() {
            // Never emit zero-sized data: the pointer must be valid even for "".
            names.push(0);
        }
        let names = self.cx.static_bytes(names, 1);
        let table = self.cx.static_bytes(table, 8);
        // A bit for each key the object has now.
        let mask = self.temp(Ty::U64);
        self.assign(Place::local(mask), Rvalue::Use(cint(fixed.into(), Ty::U64)));
        for &&(index, _, optional) in keys {
            if !optional || index as usize >= n {
                continue;
            }
            let t = self.cx.member_ty(ty, index);
            let fp = self.field_place(vp, ty, index);
            let present = self.field_present(&fp, ty, index, t);
            let bit = self.rvalue_temp(Ty::U64, Rvalue::Cast(present, Ty::U64));
            let bit = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Shl, bit, cint(index.into(), Ty::U64)),
            );
            let m = Operand::Copy(Place::local(mask));
            let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, m, bit));
            self.assign(Place::local(mask), Rvalue::Use(m));
        }
        // Room for every key and the one store past them.
        let room = cint(keys.len() as i128 + 1, Ty::U64);
        self.reserve(arr, str_, room);
        let len = self.temp(Ty::U64);
        let at = Rvalue::Use(Operand::Copy(proj(arr, Proj::Field(1))));
        self.assign(Place::local(len), at);
        // `rest`: the nibbles not read yet, the next one lowest.
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp.clone())));
        let rest = self.temp(Ty::U64);
        let shifted = Rvalue::Binary(BinOp::UShr, w.clone(), cint(4, Ty::U64));
        self.assign(Place::local(rest), shifted);
        let count = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(15, Ty::U64)));
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, count, |lw, _| {
            let r = Operand::Copy(Place::local(rest));
            let x = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, r.clone(), cint(15, Ty::U64)),
            );
            let next = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, r, cint(4, Ty::U64)));
            lw.assign(Place::local(rest), Rvalue::Use(next));
            // The entry of field `x` (16 entries: whatever the nibble, within the table).
            let off = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Mul, x.clone(), cint(16, Ty::U64)),
            );
            let base = Operand::Const(Const::Static(table), Ty::Ptr);
            let entry = lw.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, base, off));
            let Operand::Copy(ep) = entry.clone() else {
                super::ice("pointer temp")
            };
            let at = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Use(Operand::Copy(proj(&ep, Proj::Deref(Ty::U64)))),
            );
            let second = lw.rvalue_temp(
                Ty::Ptr,
                Rvalue::Binary(BinOp::PtrAdd, entry, cint(8, Ty::U64)),
            );
            let Operand::Copy(sp) = second else {
                super::ice("pointer temp")
            };
            let w1 = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Use(Operand::Copy(proj(&sp, Proj::Deref(Ty::U64)))),
            );
            let text = Operand::Const(Const::Static(names), Ty::Ptr);
            let ptr = lw.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, text, at));
            let ptr = lw.rvalue_temp(Ty::U64, Rvalue::Cast(ptr, Ty::U64));
            let s = lw.rvalue_temp(
                Ty::Agg(STR_AGG),
                Rvalue::Aggregate(STR_AGG, vec![ptr, w1, cint(0, Ty::U64)]),
            );
            let lv = Operand::Copy(Place::local(len));
            let p = lw.elem_place(arr, lv.clone(), str_);
            lw.store(p, s);
            let m = Operand::Copy(Place::local(mask));
            let has = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, m, x));
            let has = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, has, cint(1, Ty::U64)),
            );
            let more = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, lv, has));
            lw.assign(Place::local(len), Rvalue::Use(more));
        });
        let lv = Rvalue::Use(Operand::Copy(Place::local(len)));
        self.assign(proj(arr, Proj::Field(1)), lv);
    }
}
