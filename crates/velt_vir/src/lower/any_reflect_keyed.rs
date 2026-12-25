//! The entries reflection lists for a std `Set` and for a prelude `Map` whose keys are not
//! strings, held as `any`, and for a program's subclass of either without fields of its own: a
//! set's elements named `"value"`, a map's keys and values alternating, named `"key"` and `"value"`
//! (no pair type to box for each map), in insertion order, so `deepEqual` of an `any` compares
//! them as Node compares a `Set` or a `Map` (std/lang/equal/collections.velt). An entry is a slot
//! of the map's entry arrays: a deleted one has the name `""` and the value `undefined`, as a
//! `Map<string, V>`'s, so each read is one slot. Such a map's `repr` is `keyed` (`reflect_info`),
//! which tells it from a `Map<string, V>`, whose entries are named by their keys. Listing them notes
//! `stdUsed("anyCollections")` (velt_sema `ANY_COLLECTIONS`): std compares their members only in a
//! program that has one.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::super::operand::proj;
use super::super::{cint, FnLower};
use super::{Entries, MAP_KEYS, MAP_VALUES};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The std `Set` or prelude `Map` type that `ty` is, or that the class `ty` extends (its base
    /// types with `ty`'s type arguments), and whether it is a set; `None` for another type, and for
    /// a subclass with fields of its own: its members alone don't tell it (Node compares those
    /// fields too), so it stays an ordinary class.
    pub(super) fn keyed_std(&mut self, ty: TyId) -> Option<(TyId, bool)> {
        let mut cur = ty;
        loop {
            if self.std_set(cur).is_some() {
                return Some((cur, true));
            }
            if self.prelude_map(cur).is_some() {
                return Some((cur, false));
            }
            let TyKind::Adt(d, args) = self.cx.kind(cur) else {
                return None;
            };
            if self.cx.adt_def(d).kind != velt_sema::hir::AdtKind::Class {
                return None;
            }
            let base = self.cx.adt_def(d).base?;
            let next = self.cx.subst(base, &args);
            if self.own_fields(d, next) {
                return None;
            }
            cur = next;
        }
    }

    /// Does the class `d` declare fields past those of its base type `base`?
    fn own_fields(&self, d: DefId, base: TyId) -> bool {
        let TyKind::Adt(b, _) = self.cx.kind(base) else {
            return false;
        };
        self.cx.adt_def(d).fields.len() > self.cx.adt_def(b).fields.len()
    }

    /// Is `ty` a program's subclass of a std `Set` or `Map` (not the std class itself)?
    pub(super) fn keyed_subclass(&mut self, ty: TyId) -> bool {
        self.keyed_std(ty).is_some_and(|(std, _)| std != ty)
    }

    /// The entries of `ty` when it is a std `Set`, a prelude `Map` with keys that are not strings,
    /// or a subclass of either (of a `Map` with any keys): `Some(Unlisted)` when its keys or values
    /// can't be boxed; `None` for another type.
    pub(super) fn reflect_keyed_entries(&mut self, ty: TyId) -> Option<Entries> {
        let (std, set) = self.keyed_std(ty)?;
        if set {
            let (t, v) = self.std_set(std)?;
            if !self.reflect_boxable(t) {
                return Some(Entries::Unlisted);
            }
            let map = self.cx.adt_field_tys(std)[0];
            self.cx.note_std_use(velt_sema::ANY_COLLECTIONS);
            return Some(Entries::Keyed {
                set: true,
                map,
                k: t,
                v,
            });
        }
        let (k, v) = self.prelude_map(std)?;
        if matches!(self.cx.kind(k), TyKind::Str) && std == ty {
            return None;
        }
        if !self.reflect_boxable(k) || !self.reflect_boxable(v) {
            return Some(Entries::Unlisted);
        }
        self.cx.note_std_use(velt_sema::ANY_COLLECTIONS);
        Some(Entries::Keyed {
            set: false,
            map: std,
            k,
            v,
        })
    }

    /// The prelude `Map` of the set or map held in `data` (`set`: the set's, in its field 0; a
    /// subclass object starts with the std class's fields).
    fn keyed_map(&mut self, data: vir::Local, ty: TyId, set: bool) -> Place {
        let vp = self.any_value_place(data, ty);
        match set {
            true => self.field_place(&vp, ty, 0),
            false => vp,
        }
    }

    /// Answers `OP_COUNT`: the map's entry slots, live or deleted, twice for a map.
    pub(super) fn reflect_keyed_count(
        &mut self,
        data: vir::Local,
        ty: TyId,
        (set, map): (bool, TyId),
    ) {
        let mp = self.keyed_map(data, ty, set);
        let tys = self.cx.adt_field_tys(map);
        let keys = self.field_place(&mp, map, MAP_KEYS);
        let keys = self.content(&keys, tys[MAP_KEYS as usize]);
        let mut n = Operand::Copy(proj(&keys, Proj::Field(1)));
        if !set {
            n = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, n.clone(), n));
        }
        self.terminate(Terminator::Return(n));
    }

    /// Answers `OP_NAME` (into `text`) or `OP_VALUE` (into `value`) for entry `index`: the set's
    /// slot `index` (`"value"`, the element), or the key (`index` even: `"key"`) or value (odd:
    /// `"value"`) of the map's slot `index / 2`; a deleted slot, or past them, no entry.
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
        let keys = self.field_place(&mp, map, MAP_KEYS);
        let keys = self.content(&keys, tys[MAP_KEYS as usize]);
        let values = self.field_place(&mp, map, MAP_VALUES);
        let values = self.content(&values, tys[MAP_VALUES as usize]);
        let TyKind::Array(slot_t) = self.cx.kind(tys[MAP_VALUES as usize]) else {
            super::super::ice("Map.entryValues is not an array")
        };
        let len = Operand::Copy(proj(&keys, Proj::Field(1)));
        let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len));
        let (yes, none) = (self.new_block(), self.new_block());
        self.branch(inside, yes, none);
        self.switch_to(yes);
        let slot = self.elem_place(&values, i.clone(), slot_t);
        let (live, vp, v) = self.map_entry_live(&mp, map, (i.clone(), &slot, slot_t, v));
        let read = self.new_block();
        self.branch(live, read, none);
        self.switch_to(read);
        let kp = self.elem_place(&keys, i, k);
        if set {
            self.keyed_out(text, value, "value", (Operand::Copy(kp), k));
            self.switch_to(none);
            self.reflect_nothing(text, value);
            return;
        }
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
        self.keyed_out(text, value, "key", (Operand::Copy(kp), k));
        self.switch_to(value_bb);
        self.keyed_out(text, value, "value", (Operand::Copy(vp), v));
        self.switch_to(none);
        self.reflect_nothing(text, value);
    }

    /// The entry named `name` holding the value at `p` (of type `t`): its name into `text`, its
    /// value boxed into `value`; returns 0.
    fn keyed_out(
        &mut self,
        text: Option<&Place>,
        value: Option<&Place>,
        name: &str,
        (p, t): (Operand, TyId),
    ) {
        if let Some(tp) = text {
            let s = self.str_lit(name);
            self.assign(tp.clone(), Rvalue::Use(s));
        }
        if let Some(out) = value {
            self.reflect_box(p, t, out, false);
        }
        self.ret_u64(0);
    }
}
