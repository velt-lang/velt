//! Building a key order word at run time from the keys of the objects a spread reads
//! (spread_word.rs), from nothing or from the word of the first of them.

use velt_sema::hir::{TyId, TyKind};

use super::super::{cint, FnLower};
use super::SourcePlace;
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// A word being built.
#[derive(Clone, Copy)]
pub(super) struct Words {
    pub(super) out: vir::Local,
    /// The shift of the next nibble of a word gathered from nothing ([`FnLower::word_start`]);
    /// `None`: `out` lists every key from the start, those not placed yet anywhere, as nothing
    /// lists a key an object lacks ([`FnLower::word_from`]). A key placed moves last.
    pub(super) at: Option<vir::Local>,
    /// A bit for each key placed.
    pub(super) seen: vir::Local,
}

impl FnLower<'_, '_> {
    /// A word starting as the one of the first source `(bp, st, pairs)`, where that gives its
    /// fields at the same index in the result, whose other fields (of `n`) come after them, and
    /// carries a word: its keys come first, as it lists them, and only those another source or
    /// the literal adds are placed after them.
    pub(super) fn word_from(&mut self, (bp, st, pairs): &SourcePlace, n: u32) -> Option<Words> {
        let TyKind::Adt(sd, _) = self.cx.kind(*st) else {
            return None;
        };
        let given = self.cx.adt_def(sd).fields.len() as u32;
        let same = given <= n
            && n <= 15
            && pairs.len() == given as usize
            && pairs.iter().all(|p| p[0] == p[1]);
        if !same || self.cx.is_class(*st) {
            return None;
        }
        let wp = self.source_order(bp, *st)?;
        let has = self.keys_given(bp, *st, pairs);
        let seen = self.keys_mask(&has);
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(Operand::Copy(wp)));
        if given < n {
            // The count is the low nibble: `given` to `n`, and the result's own fields last.
            let more = (given..n).fold(0u64, |w, i| w | u64::from(i) << (4 + 4 * i));
            let more = cint((more | u64::from(given ^ n)).into(), Ty::U64);
            let o = Operand::Copy(Place::local(out));
            self.assign(Place::local(out), Rvalue::Binary(BinOp::BitXor, o, more));
        }
        Some(Words {
            out,
            at: None,
            seen,
        })
    }

    /// A word being built: `out` gathers nibbles from bit 4 on, `at` is the next one's shift,
    /// `seen` the fields placed.
    pub(super) fn word_start(&mut self) -> Words {
        let (out, at, seen) = (self.temp(Ty::U64), self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(at), Rvalue::Use(cint(4, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        Words {
            out,
            at: Some(at),
            seen,
        }
    }

    /// The word, the `n` fields never placed after the others in declaration order.
    pub(super) fn word_end(&mut self, words: Words, n: u32) -> Operand {
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, cint(n.into(), Ty::U64), |lw, i| {
            lw.place_key(words, i, None)
        });
        let o = Operand::Copy(Place::local(words.out));
        self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitOr, o, cint(n.into(), Ty::U64)),
        )
    }

    /// The fields a source at `bp` of type `st` gives (`pairs`), and for an optional one whether
    /// the source has it, read before the fields move.
    pub(super) fn keys_given(
        &mut self,
        bp: &Place,
        st: TyId,
        pairs: &[[u32; 2]],
    ) -> Vec<(u32, Option<Operand>)> {
        let mut has: Vec<(u32, Option<Operand>)> = vec![];
        for p in pairs {
            if has.iter().any(|(j, _)| *j == p[1]) {
                continue;
            }
            let optional = matches!(self.cx.kind(st), TyKind::Adt(sd, _)
                if self.cx.adt_def(sd).fields.get(p[1] as usize).is_some_and(|f| f.optional));
            let present = match optional {
                true => Some(match self.held_present(bp, p[1]) {
                    Some(held) => held,
                    None => self.spread_has(bp, st, p[1]),
                }),
                false => None,
            };
            has.push((p[1], present));
        }
        has
    }

    /// A bit for each field of `has` ([`Self::keys_given`]) the source gives now.
    pub(super) fn keys_mask(&mut self, has: &[(u32, Option<Operand>)]) -> vir::Local {
        let fixed = (has.iter())
            .filter(|(j, h)| h.is_none() && *j < 15)
            .fold(0u64, |m, (j, _)| m | (1 << j));
        let mask = self.temp(Ty::U64);
        self.assign(Place::local(mask), Rvalue::Use(cint(fixed.into(), Ty::U64)));
        for (j, h) in has {
            let Some(present) = h.clone().filter(|_| *j < 15) else {
                continue;
            };
            let bit = self.rvalue_temp(Ty::U64, Rvalue::Cast(present, Ty::U64));
            let bit = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Shl, bit, cint((*j).into(), Ty::U64)),
            );
            let m = Operand::Copy(Place::local(mask));
            let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, m, bit));
            self.assign(Place::local(mask), Rvalue::Use(m));
        }
        mask
    }

    /// The keys of a source at `bp` of type `st` (`pairs`: index in the result, index in the
    /// source), in the order its object lists them, each only while the source has it.
    pub(super) fn place_source(&mut self, words: Words, bp: &Place, st: TyId, pairs: &[[u32; 2]]) {
        let has = self.keys_given(bp, st, pairs);
        // A class object: its keys as its word lists them, a declared field only while it is
        // there (class_order.rs).
        if let Some(wp) = self.class_word_place(bp, st) {
            let items: Vec<(u32, u32)> = has.iter().map(|(j, _)| (*j, *j)).collect();
            let refs: Vec<&(u32, u32)> = items.iter().collect();
            self.class_each_key(wp, st, &refs, &mut |lw, &j| {
                for p in pairs.iter().filter(|p| p[1] == j) {
                    lw.place_key(words, cint(p[0].into(), Ty::U64), None);
                }
            });
            return;
        }
        match self.source_order(bp, st) {
            // Its own word: the keys in its order, at run time, in one loop: `map` holds the
            // result's index of each source field (a nibble each, 15 for none), `mask` a bit for
            // each field the source gives now.
            Some(wp) => {
                let mut map = u64::MAX;
                for p in pairs.iter().filter(|p| p[0] < 15 && p[1] < 15) {
                    map &= !(15 << (4 * p[1]));
                    map |= u64::from(p[0]) << (4 * p[1]);
                }
                let mask = self.keys_mask(&has);
                if words.at.is_none() && pairs.iter().all(|p| p[0] == p[1] && p[0] < 15) {
                    return self.place_new(words, wp, mask);
                }
                self.place_word(words, wp, map, Some(mask));
            }
            // Its type's order.
            None => {
                let TyKind::Adt(sd, _) = self.cx.kind(st) else {
                    return;
                };
                for j in self.static_order(sd) {
                    for p in pairs.iter().filter(|p| p[1] == j) {
                        let present = has.iter().find(|(x, _)| *x == j).and_then(|h| h.1.clone());
                        self.place_key(words, cint(p[0].into(), Ty::U64), present);
                    }
                }
            }
        }
    }

    /// The keys in `mask` not placed yet moved last in a word that lists them all
    /// ([`Words::at`]), in the order of the object's own word at `wp`, whose fields have the
    /// result's indices: most often there are none, or one or two.
    pub(super) fn place_new(&mut self, words: Words, wp: Place, mask: vir::Local) {
        let copy = |l| Operand::Copy(Place::local(l));
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp)));
        let mut op = |b, x: Operand, y: Operand| self.rvalue_temp(Ty::U64, Rvalue::Binary(b, x, y));
        let both = op(BinOp::BitOr, copy(words.seen), copy(mask));
        let more = op(BinOp::BitXor, both.clone(), copy(words.seen));
        let (new, rest) = (self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(new), Rvalue::Use(more));
        self.assign(Place::local(rest), Rvalue::Use(w));
        self.assign(Place::local(words.seen), Rvalue::Use(both));
        let (head, body, add, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.goto(head);
        self.switch_to(head);
        let left = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, copy(new), cint(0, Ty::U64)),
        );
        self.branch(left, body, done);
        self.switch_to(body);
        let mut op = |b, x: Operand, y: Operand| self.rvalue_temp(Ty::U64, Rvalue::Binary(b, x, y));
        let next = op(BinOp::UShr, copy(rest), cint(4, Ty::U64));
        let i = op(BinOp::BitAnd, next.clone(), cint(15, Ty::U64));
        let bit = op(BinOp::Shl, cint(1, Ty::U64), i.clone());
        let hit = op(BinOp::BitAnd, copy(new), bit.clone());
        self.assign(Place::local(rest), Rvalue::Use(next));
        let hit = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, hit, cint(0, Ty::U64)));
        self.branch(hit, add, head);
        self.switch_to(add);
        let w = self.moved_last(copy(words.out), i);
        self.assign(Place::local(words.out), Rvalue::Use(w));
        self.assign(
            Place::local(new),
            Rvalue::Binary(BinOp::BitXor, copy(new), bit),
        );
        self.goto(head);
        self.switch_to(done);
    }

    /// The keys of an object next in the result's word, in the order of the object's own word at
    /// `wp`: `map` holds the result's index of each of its fields (a nibble each, 15 for none),
    /// `mask` a bit for each field it gives (none: the fields `map` names).
    pub(super) fn place_word(
        &mut self,
        words: Words,
        wp: Place,
        map: u64,
        mask: Option<vir::Local>,
    ) {
        let w = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(wp)));
        let rest = self.temp(Ty::U64);
        self.assign(
            Place::local(rest),
            Rvalue::Binary(BinOp::UShr, w.clone(), cint(4, Ty::U64)),
        );
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let count = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, w, cint(15, Ty::U64)));
        self.count_loop(k, count, |lw, _| {
            let r = Operand::Copy(Place::local(rest));
            let j = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, r.clone(), cint(15, Ty::U64)),
            );
            let shifted = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, r, cint(4, Ty::U64)));
            lw.assign(Place::local(rest), Rvalue::Use(shifted));
            // Past a key the object doesn't give now, or of none of the result's fields.
            let next = mask.map(|mask| {
                let m = Operand::Copy(Place::local(mask));
                let bit = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, m, j.clone()));
                let one = cint(1, Ty::U64);
                let bit = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, bit, one));
                let ne = Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64));
                let given = lw.rvalue_temp(Ty::Bool, ne);
                let (hit, next) = (lw.new_block(), lw.new_block());
                lw.branch(given, hit, next);
                lw.switch_to(hit);
                next
            });
            let shift = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, j, cint(2, Ty::U64)));
            let at = cint(i128::from(map), Ty::U64);
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, at, shift));
            let i = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, i, cint(15, Ty::U64)));
            let next = next.unwrap_or_else(|| {
                let ne = Rvalue::Binary(BinOp::Ne, i.clone(), cint(15, Ty::U64));
                let named = lw.rvalue_temp(Ty::Bool, ne);
                let (hit, next) = (lw.new_block(), lw.new_block());
                lw.branch(named, hit, next);
                lw.switch_to(hit);
                next
            });
            lw.place_key(words, i, None);
            lw.goto(next);
            lw.switch_to(next);
        });
    }

    /// Field index `i` goes next in the word (`out`, `at`, `seen`) unless placed already, or
    /// unless `present` says the key is not there.
    pub(super) fn place_key(&mut self, words: Words, i: Operand, present: Option<Operand>) {
        let Words { out, at, seen } = words;
        let done = self.new_block();
        if let Some(p) = present {
            let go = self.new_block();
            self.branch(p, go, done);
            self.switch_to(go);
        }
        let sv = Operand::Copy(Place::local(seen));
        let bit = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Shl, cint(1, Ty::U64), i.clone()),
        );
        let m = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, sv.clone(), bit.clone()),
        );
        let new = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, m, cint(0, Ty::U64)));
        let add = self.new_block();
        self.branch(new, add, done);
        self.switch_to(add);
        match at {
            Some(at) => self.or_nibble(out, at, i),
            None => {
                let w = self.moved_last(Operand::Copy(Place::local(out)), i);
                self.assign(Place::local(out), Rvalue::Use(w));
            }
        }
        let s = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, sv, bit));
        self.assign(Place::local(seen), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(done);
    }
}
