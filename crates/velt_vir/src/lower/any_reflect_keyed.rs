//! The entries reflection lists for a std `Set` and for a prelude `Map` whose keys are not
//! strings, held as `any`: a set's elements, and a map's keys and values alternating (`key0`,
//! `value0`, `key1`, …: no pair type to box for each map), in insertion order and without names, so `deepEqual` of an `any` compares them as Node compares a
//! `Set` or a `Map` (std/lang/equal/generated.velt). Only the live entries are listed: a set or a
//! map with no deleted entry reads entry `i` at position `i`; one with deleted entries scans for
//! the `i`-th live one. Such a map's `repr` is `keyed` (`reflect_info`), which tells it from a
//! `Map<string, V>`, whose entries are named by their keys.

use velt_sema::hir::{TyId, TyKind};

use super::super::operand::proj;
use super::super::{cint, FnLower};
use super::{Entries, MAP_KEYS, MAP_VALUES};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Field indexes of the prelude `Map` (std/prelude/map.velt): its live entries, its deleted ones.
const MAP_SIZE: u32 = 0;
const MAP_DEAD: u32 = 3;

impl FnLower<'_, '_> {
    /// The entries of `ty` when it is a std `Set` or a prelude `Map` with keys that are not
    /// strings: `Some(Unlisted)` when its keys or values can't be boxed; `None` for another type.
    pub(super) fn reflect_keyed_entries(&mut self, ty: TyId) -> Option<Entries> {
        if let Some((t, v)) = self.std_set(ty) {
            if !self.reflect_boxable(t) {
                return Some(Entries::Unlisted);
            }
            let map = self.cx.adt_field_tys(ty)[0];
            return Some(Entries::Keyed {
                set: true,
                map,
                k: t,
                v,
            });
        }
        let (k, v) = self.prelude_map(ty)?;
        if matches!(self.cx.kind(k), TyKind::Str) {
            return None;
        }
        if !self.reflect_boxable(k) || !self.reflect_boxable(v) {
            return Some(Entries::Unlisted);
        }
        Some(Entries::Keyed {
            set: false,
            map: ty,
            k,
            v,
        })
    }

    /// The prelude `Map` of the set or map held in `data` (`set`: the set's, in its field 0).
    fn keyed_map(&mut self, data: vir::Local, ty: TyId, set: bool) -> Place {
        let vp = self.any_value_place(data, ty);
        match set {
            true => self.field_place(&vp, ty, 0),
            false => vp,
        }
    }

    /// Answers `OP_COUNT`: the set's live elements, or twice the map's live entries.
    pub(super) fn reflect_keyed_count(
        &mut self,
        data: vir::Local,
        ty: TyId,
        (set, map): (bool, TyId),
    ) {
        let mp = self.keyed_map(data, ty, set);
        let n = Operand::Copy(self.field_place(&mp, map, MAP_SIZE));
        let mut n = self.rvalue_temp(Ty::U64, Rvalue::Cast(n, Ty::U64));
        if !set {
            n = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, n.clone(), n));
        }
        self.terminate(Terminator::Return(n));
    }

    /// Answers `OP_NAME` (into `text`: `""`) or `OP_VALUE` (into `value`) for entry `index`: the
    /// set's live element `index`, or the key (`index` even) or value (odd) of the map's live
    /// entry `index / 2`; past them, no entry.
    pub(super) fn reflect_keyed_entry(
        &mut self,
        (data, index): (vir::Local, vir::Local),
        ty: TyId,
        (set, map, k, v): (bool, TyId, TyId, TyId),
        text: Option<&Place>,
        value: Option<&Place>,
    ) {
        let mut i = Operand::Copy(Place::local(index));
        if !set {
            let half = Rvalue::Binary(BinOp::UShr, i.clone(), cint(1, Ty::U64));
            i = self.rvalue_temp(Ty::U64, half);
        }
        let mp = self.keyed_map(data, ty, set);
        let tys = self.cx.adt_field_tys(map);
        let size = Operand::Copy(self.field_place(&mp, map, MAP_SIZE));
        let size = self.rvalue_temp(Ty::U64, Rvalue::Cast(size, Ty::U64));
        let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), size));
        let (yes, none) = (self.new_block(), self.new_block());
        self.branch(inside, yes, none);
        self.switch_to(yes);
        let keys = self.field_place(&mp, map, MAP_KEYS);
        let keys = self.content(&keys, tys[MAP_KEYS as usize]);
        let values = self.field_place(&mp, map, MAP_VALUES);
        let values = self.content(&values, tys[MAP_VALUES as usize]);
        let TyKind::Array(slot_t) = self.cx.kind(tys[MAP_VALUES as usize]) else {
            super::super::ice("Map.entryValues is not an array")
        };
        // The position of live entry `i`: `i` itself without deleted entries, else a scan.
        let pos = self.temp(Ty::U64);
        self.assign(Place::local(pos), Rvalue::Use(i.clone()));
        let dead = Operand::Copy(self.field_place(&mp, map, MAP_DEAD));
        let dead = self.rvalue_temp(Ty::U64, Rvalue::Cast(dead, Ty::U64));
        let dense = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, dead, cint(0, Ty::U64)));
        let (read, scan) = (self.new_block(), self.new_block());
        self.branch(dense, read, scan);
        self.switch_to(scan);
        let seen = self.temp(Ty::U64);
        self.assign(Place::local(pos), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        let (head, body, live_bb, next) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.goto(head);
        self.switch_to(head);
        let p = Operand::Copy(Place::local(pos));
        let len = Operand::Copy(proj(&keys, Proj::Field(1)));
        let left = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, p.clone(), len));
        self.branch(left, body, none);
        self.switch_to(body);
        let slot = self.elem_place(&values, p.clone(), slot_t);
        let (live, _) = self.map_entry_live(&mp, map, (p.clone(), &slot, slot_t, v));
        self.branch(live, live_bb, next);
        self.switch_to(live_bb);
        let s = Operand::Copy(Place::local(seen));
        let hit = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, s.clone(), i));
        let count = self.new_block();
        self.branch(hit, read, count);
        self.switch_to(count);
        self.assign(
            Place::local(seen),
            Rvalue::Binary(BinOp::Add, s, cint(1, Ty::U64)),
        );
        self.goto(next);
        self.switch_to(next);
        self.assign(
            Place::local(pos),
            Rvalue::Binary(BinOp::Add, p, cint(1, Ty::U64)),
        );
        self.goto(head);
        // Live entry `i`, at `pos`.
        self.switch_to(read);
        if let Some(tp) = text {
            let s = self.str_lit("");
            self.assign(tp.clone(), Rvalue::Use(s));
        }
        if let Some(out) = value {
            let p = Operand::Copy(Place::local(pos));
            let kp = self.elem_place(&keys, p.clone(), k);
            if set {
                self.reflect_box(Operand::Copy(kp), k, out, false);
            } else {
                let odd = Rvalue::Binary(
                    BinOp::BitAnd,
                    Operand::Copy(Place::local(index)),
                    cint(1, Ty::U64),
                );
                let odd = self.rvalue_temp(Ty::U64, odd);
                let (key_bb, value_bb) = (self.new_block(), self.new_block());
                self.terminate(Terminator::Switch {
                    value: odd,
                    cases: vec![(0, key_bb)],
                    default: value_bb,
                });
                self.switch_to(key_bb);
                self.reflect_box(Operand::Copy(kp), k, out, false);
                self.ret_u64(0);
                self.switch_to(value_bb);
                let slot = self.elem_place(&values, p.clone(), slot_t);
                let (_, vp) = self.map_entry_live(&mp, map, (p, &slot, slot_t, v));
                self.reflect_box(Operand::Copy(vp), v, out, false);
            }
        }
        self.ret_u64(0);
        self.switch_to(none);
        self.reflect_nothing(text, value);
    }
}
