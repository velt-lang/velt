//! Class ids and displays (class_test.rs). A class's id comes from its qualified name alone, and a
//! class's display lists the ids of its bases from the root down to itself, so neither moves when
//! the program adds, removes or reorders other classes: the library's vtables, `instanceof` tests
//! and type descriptors compile the same whatever the entry file declares (#2943; with ids from a
//! pre-order walk of the whole hierarchy, a new subclass of `Error` renumbered every class after
//! it and recompiled every codegen unit of the program).

pub(in crate::lower) mod texts;

use rustc_hash::FxHashMap;

use velt_sema::hir::{self, AdtKind, DefId, TyKind};

use super::record::{self, Say as _};
use super::Cx;
use crate::lower::record::Overview;
use crate::vir::{Const, StaticData, StaticId};

/// Class ids are below this (`class_test::VALUE_IDS` and the marker words are above).
const ID_BITS: u32 = 48;

/// Every display holds at least this many ids (0 past its class's own), so an `instanceof` test
/// of a class at a depth below it reads the display's word of its id without first reading
/// the depth of the object's class (`class_test.rs` `display_test`).
pub(in crate::lower) const FIXED_DEPTHS: u64 = 6;

/// The words a display starts with: the addresses of its class's texts ([`texts`]), which its depth and
/// its ids follow.
pub(in crate::lower) const TEXTS: usize = 2;
/// What `x.constructor.name` gives.
const TEXT_NAME: usize = 0;
/// What `Object.prototype.toString.call(x)` gives.
const TEXT_TAG: usize = 1;

/// What identifies class `d` at run time: its id, in the class id slot of its tables, and its depth
/// (0 for a class without a base), the index of its id in its subclasses' displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lower) struct ClassKey {
    pub(in crate::lower) id: u64,
    pub(in crate::lower) depth: u64,
}

impl Cx<'_> {
    /// The id and depth of class `d`.
    pub(in crate::lower) fn class_key(&mut self, d: DefId) -> ClassKey {
        crate::lower::record::answer("class_key", d, |o| self.find_class_key(d, o))
    }

    fn find_class_key(&mut self, d: DefId, o: Overview<'_>) -> ClassKey {
        if self.lay.class_ids.is_none() {
            self.lay.class_ids = Some(self.class_keys(o));
        }
        let keys = self.lay.class_ids.as_ref();
        keys.and_then(|m| m.get(&d).copied())
            .unwrap_or_else(|| super::ice("instanceof of a non-class type"))
    }

    /// The id of class `d`.
    pub(in crate::lower) fn class_id(&mut self, d: DefId) -> u64 {
        self.class_key(d).id
    }

    /// The base class of class `d`, if it has one.
    pub(in crate::lower) fn class_base(&self, d: DefId) -> Option<DefId> {
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return None;
        };
        a.base.and_then(|b| match self.raw_kind(b) {
            TyKind::Adt(bd, _) => Some(*bd),
            _ => None,
        })
    }

    /// Is class `s` a subclass of class `d` (not `d` itself)?
    pub(in crate::lower) fn extends(&self, s: DefId, d: DefId) -> bool {
        let mut cur = self.class_base(s);
        while let Some(b) = cur {
            if b == d {
                return true;
            }
            cur = self.class_base(b);
        }
        false
    }

    /// Every class's key: its id from its qualified name ([`class_hash`]; the second class of a
    /// name is keyed `name#1`, and so on, in definition order), its depth from its bases.
    fn class_keys(&self, o: Overview<'_>) -> FxHashMap<DefId, ClassKey> {
        let mut named: Vec<(DefId, String)> = vec![];
        let mut seen: FxHashMap<&str, u32> = FxHashMap::default();
        for i in 0..self.hir.all_defs(o).len() {
            let d = DefId(i as u32);
            // A `declare c type` is never an object with a class header: no id (#4125).
            if let hir::Def::Adt(a) = self.hir.def(d) {
                if a.kind == AdtKind::Class && !a.c_type {
                    let n = seen.entry(a.name.as_str()).or_insert(0);
                    named.push(match *n {
                        0 => (d, a.name.clone()),
                        k => (d, format!("{}#{k}", a.name)),
                    });
                    *n += 1;
                }
            }
        }
        let ids = assign_ids(&named, class_hash).unwrap_or_else(|(a, b)| {
            super::ice(format!(
                "classes `{a}` and `{b}` have the same class id: rename one of them"
            ))
        });
        let mut keys = FxHashMap::default();
        for (d, _) in &named {
            let mut depth = 0;
            let mut cur = self.class_base(*d);
            while let Some(b) = cur {
                depth += 1;
                cur = self.class_base(b);
            }
            keys.insert(*d, ClassKey { id: ids[d], depth });
        }
        keys
    }

    /// The display of class `d`: its texts, its depth, then the ids of its bases from the root down and its
    /// own (`class_test.rs` `instance_test`). Plain bytes where the class has no texts: every codegen
    /// unit may have a copy.
    pub(in crate::lower) fn class_display(&mut self, d: DefId) -> StaticId {
        record::named("display", || d.say());
        if let Some(&s) = self.lay.class_displays.get(&d) {
            return s;
        }
        let _apart = record::apart();
        let mut chain = vec![d];
        while let Some(b) = self.class_base(*chain.last().unwrap_or(&d)) {
            chain.push(b);
        }
        let key = self.class_key(d);
        let mut words = vec![key.depth];
        for &c in chain.iter().rev() {
            words.push(self.class_id(c));
        }
        let texts = self.texts_of_class(d);
        let s = self.display_static(&words, texts);
        self.lay.class_displays.insert(d, s);
        s
    }

    /// The display of every table that is not a class's: depth 0 and ids 0, which no class has,
    /// so an `instanceof` test of a value with such a table is false.
    pub(in crate::lower) fn empty_display(&mut self) -> StaticId {
        if let Some(s) = self.lay.empty_display {
            return s;
        }
        let s = self.display_static(&[0], [None; TEXTS]);
        self.lay.empty_display = Some(s);
        s
    }

    /// A display of `texts` and `words`, padded with ids 0 to [`FIXED_DEPTHS`] ids.
    fn display_static(&mut self, words: &[u64], texts: [Option<StaticId>; TEXTS]) -> StaticId {
        let len = words.len().max(1 + FIXED_DEPTHS as usize);
        let padded = words.iter().copied().chain(std::iter::repeat(0)).take(len);
        let relocs = (0u32..).step_by(8).zip(texts);
        self.statics.push(StaticData {
            bytes: ([0; TEXTS].into_iter().chain(padded))
                .flat_map(|w| w.to_le_bytes())
                .collect(),
            align: 8,
            relocs: (relocs.filter_map(|(at, t)| Some((at, Const::Static(t?))))).collect(),
            // A test reads its ids.
            address_free: true,
            ..Default::default()
        });
        StaticId(self.statics.len() as u32 - 1)
    }
}

/// The id of each class of `classes` (definition and key) by `hash` of its key, or the keys of two
/// classes whose ids are the same: an `instanceof` test then could not tell them apart.
pub(in crate::lower) fn assign_ids(
    classes: &[(DefId, String)],
    hash: impl Fn(&str) -> u64,
) -> Result<FxHashMap<DefId, u64>, (String, String)> {
    let mut by_id: FxHashMap<u64, &str> = FxHashMap::default();
    let mut ids = FxHashMap::default();
    for (d, key) in classes {
        let id = hash(key);
        if let Some(other) = by_id.insert(id, key) {
            return Err((other.to_string(), key.clone()));
        }
        ids.insert(*d, id);
    }
    Ok(ids)
}

/// The id of a class keyed `key`: FNV-1a of it, folded to `ID_BITS` bits, never 0 (no class's
/// id: the id word of other types' tables).
pub(in crate::lower) fn class_hash(key: &str) -> u64 {
    let h = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let folded = (h ^ (h >> ID_BITS)) & ((1 << ID_BITS) - 1);
    folded.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_ids_are_below_the_value_ids_and_never_zero() {
        for key in ["", "a", "main::A", "std::lang::Error", "main::A#1"] {
            let id = class_hash(key);
            assert!(
                id > 0 && id < super::super::class_test::VALUE_IDS,
                "{key}: {id}"
            );
        }
        assert_ne!(class_hash("main::A"), class_hash("main::A#1"));
    }

    /// Two classes whose ids are the same are reported, never given one id: an `instanceof` test
    /// of one would answer for the other.
    #[test]
    fn two_classes_with_one_id_are_refused() {
        let classes = [
            (DefId(1), "main::A".to_string()),
            (DefId(2), "main::B".to_string()),
        ];
        let same = assign_ids(&classes, |_| 7);
        assert_eq!(same, Err(("main::A".to_string(), "main::B".to_string())));
        let apart = assign_ids(&classes, class_hash).expect("distinct");
        assert_ne!(apart[&DefId(1)], apart[&DefId(2)]);
    }
}
