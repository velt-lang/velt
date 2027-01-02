//! The places of the module state's slots over the versions of a program that `velt dev` runs. Code reaches a slot
//! by its place in the block and by its key ([`ModuleState::key`]), so one variable more in a file would be other
//! code in every file after it. Each version after the first has the slots laid out here, before it is lowered: a
//! variable both have keeps its place and its key, a new one comes after the end of the block, with a key between
//! those of the variables initialized around it, and the place of one that is gone stays, which nothing
//! initializes.

use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::chunks::{self, Chunks};

use crate::hir::{AdtKind, Def, FloatTy, IntTy, ModuleState, Program, TyId, TyKind, TyTable};

/// So many places of slots that are gone are left at most: with more, they start anew.
const MOST_GONE: usize = 1_000;

/// The slots of a version, by their places.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SlotNames(Vec<Slot>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Slot {
    /// The variable. `None`: it is gone.
    name: Option<String>,
    key: u32,
    holds: Option<Holds>,
}

/// What a slot's place is filled with, where a place that stays without its variable needs no more of its type than
/// that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holds {
    Function,
    Text,
    Number,
    Bool,
    Int,
    Array,
    Object,
}

impl Holds {
    const ALL: [Holds; 7] = [
        Holds::Function,
        Holds::Text,
        Holds::Number,
        Holds::Bool,
        Holds::Int,
        Holds::Array,
        Holds::Object,
    ];

    /// (Lowering compares what the places hold, and starts anew where an object or its absence isn't an address.)
    fn of(p: &Program, kind: &TyKind) -> Option<Holds> {
        Some(match kind {
            TyKind::Adt(d, _) => match p.defs.get(d.0 as usize) {
                Some(Def::Adt(a)) if matches!(a.kind, AdtKind::Class | AdtKind::Anon) => {
                    Holds::Object
                }
                _ => return None,
            },
            TyKind::Option(of, _) if Self::of(p, p.types.kind(*of)) == Some(Holds::Object) => {
                Holds::Object
            }
            TyKind::FnPtr { .. } | TyKind::Closure(_) => Holds::Function,
            TyKind::Str => Holds::Text,
            TyKind::Float(FloatTy::F64) => Holds::Number,
            TyKind::Bool => Holds::Bool,
            TyKind::Int(IntTy::I64) => Holds::Int,
            TyKind::Array(_) => Holds::Array,
            // (What [`Self::ty`] makes of an object.)
            TyKind::Ptr(_) => Holds::Object,
            _ => return None,
        })
    }

    /// A type of that, which names no definition.
    fn ty(self, types: &mut TyTable) -> TyId {
        let bool_ = types.intern(TyKind::Bool);
        let kind = match self {
            Holds::Function => TyKind::FnPtr {
                params: vec![],
                ret: types.intern(TyKind::Unit),
                throws: types.intern(TyKind::Never),
                rest: false,
            },
            Holds::Text => TyKind::Str,
            Holds::Number => TyKind::Float(FloatTy::F64),
            Holds::Bool => TyKind::Bool,
            Holds::Int => TyKind::Int(IntTy::I64),
            Holds::Array => TyKind::Array(bool_),
            Holds::Object => TyKind::Ptr(bool_),
        };
        types.intern(kind)
    }
}

impl SlotNames {
    /// Those of `p`.
    pub fn of(p: &Program) -> SlotNames {
        let Some(m) = &p.module_state else {
            return SlotNames::default();
        };
        let tys = tys(p, m);
        let slot = |i: u32| Slot {
            name: (!m.is_gone(i)).then(|| name(p, m, i)),
            key: m.key(i, true),
            holds: tys
                .get(i as usize)
                .and_then(|t| Holds::of(p, p.types.kind(*t))),
        };
        SlotNames((0..m.slots.len() as u32).map(slot).collect())
    }

    /// Lays out the module state of `p`, the version after this one, and gives its names. Where that can't be
    /// (another order, a place that can't stay), they start anew.
    pub fn place(&self, p: &mut Program) -> SlotNames {
        if let Some(laid) = self.laid(p) {
            p.module_state = Some(laid);
        }
        SlotNames::of(p)
    }

    /// The module state of `p` laid out as here; `None` where it is as it stands, or can't be.
    fn laid(&self, p: &mut Program) -> Option<ModuleState> {
        let now = p.module_state.as_ref()?;
        if self.0.is_empty() || !now.keys.is_empty() {
            return None;
        }
        let names: Vec<String> = (0..now.slots.len() as u32)
            .map(|i| name(p, now, i))
            .collect();
        let as_it_stands = self.0.len() == names.len()
            && (self.0.iter().zip(&names).zip(0..)).all(|((slot, name), i)| {
                slot.name.as_ref() == Some(name) && slot.key == now.key(i, true)
            });
        if as_it_stands {
            return None;
        }
        // Several may have one name: in their order.
        let mut there: FxHashMap<&str, VecDeque<u32>> = FxHashMap::default();
        let mut by_key: Vec<u32> = (0..self.0.len() as u32).collect();
        by_key.sort_unstable_by_key(|&i| self.0[i as usize].key);
        for i in by_key {
            if let Some(name) = &self.0[i as usize].name {
                there.entry(name).or_default().push_back(i);
            }
        }
        // The place of each of `p`'s, in their order, and the key it has already.
        let mut places = self.0.len() as u32;
        let mut at = Vec::with_capacity(names.len());
        for name in &names {
            let found = there.get_mut(name.as_str()).and_then(VecDeque::pop_front);
            at.push(match found {
                Some(i) => (i, Some(self.0[i as usize].key)),
                // (Also one that was gone: a function of its first place may be there.)
                None => {
                    places += 1;
                    (places - 1, None)
                }
            });
        }
        let taken: FxHashSet<u32> = self.0.iter().map(|s| s.key).collect();
        let given = between(at.iter().map(|&(_, key)| key), &taken)?;
        let filled: FxHashSet<u32> = at.iter().map(|&(i, _)| i).collect();
        let gone: Vec<u32> = (0..places).filter(|i| !filled.contains(i)).collect();
        if gone.len() > MOST_GONE {
            return None;
        }
        let holds: Option<Vec<Holds>> = (gone.iter()).map(|&i| self.0[i as usize].holds).collect();
        let holds = holds?;

        let (some, tys) = (*now.slots.first()?, tys(p, now));
        let mut keys: Vec<u32> = self.0.iter().map(|s| s.key).collect();
        keys.resize(places as usize, 0);
        let mut slots = vec![some; places as usize];
        let mut parts = vec![TyId(0); places as usize];
        for (n, (&(i, _), key)) in at.iter().zip(given).enumerate() {
            let i = i as usize;
            (keys[i], slots[i], parts[i]) = (key, now.slots[n], *tys.get(n)?);
        }
        let mut process: Vec<u32> = now.process.iter().map(|&n| at[n as usize].0).collect();
        process.sort_unstable();
        let (deferred, fns) = (now.deferred, now.fns.clone());
        for (&i, holds) in gone.iter().zip(holds) {
            parts[i as usize] = holds.ty(&mut p.types);
        }
        Some(ModuleState {
            ty: p.types.intern(TyKind::Tuple(parts)),
            slots,
            keys,
            gone,
            deferred,
            process,
            fns,
        })
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        chunks::list(out, self.0.iter(), |out, slot| {
            let Slot { name, key, holds } = slot;
            chunks::list(out, name.iter(), |out, n| chunks::put(out, n.as_bytes()));
            chunks::number(out, u64::from(*key));
            let holds = holds.map_or(0, |h| h as u64 + 1);
            chunks::number(out, holds);
        });
    }

    pub fn read(c: &mut Chunks) -> Option<SlotNames> {
        let slots = c.list(|c| {
            Some(Slot {
                name: c.list(Chunks::text)?.pop(),
                key: u32::try_from(c.number()?).ok()?,
                holds: match usize::try_from(c.number()?).ok()? {
                    0 => None,
                    n => Some(*Holds::ALL.get(n - 1)?),
                },
            })
        });
        slots.map(SlotNames)
    }
}

/// The name of slot `i`'s variable.
fn name(p: &Program, m: &ModuleState, i: u32) -> String {
    match p.defs.get(m.slots[i as usize].0 as usize) {
        Some(Def::Global(g)) => g.name.clone(),
        _ => String::new(),
    }
}

/// The type of each slot.
fn tys(p: &Program, m: &ModuleState) -> Vec<TyId> {
    match p.types.kind(m.ty) {
        TyKind::Tuple(tys) => tys.clone(),
        _ => vec![],
    }
}

/// The keys `of`, with one for each that has none, in between those around it and none of `taken`. `None`: there is
/// no room, or they are not in order.
fn between(of: impl Iterator<Item = Option<u32>>, taken: &FxHashSet<u32>) -> Option<Vec<u32>> {
    let mut of = of.peekable();
    let (mut out, mut last) = (vec![], None::<u32>);
    while let Some(key) = of.next() {
        if let Some(key) = key {
            if last.is_some_and(|last| last >= key) {
                return None;
            }
            out.push(key);
            last = Some(key);
            continue;
        }
        let mut more = 1;
        while of.next_if(|key| key.is_none()).is_some() {
            more += 1;
        }
        let from = last.map_or(0, |last| last + 1);
        let by = match of.peek() {
            Some(next) => (*next)?.checked_sub(from)? / (more + 1),
            None => ModuleState::APART,
        };
        for i in 1..=more {
            let first = from.checked_add(by.checked_mul(i)?)?;
            let key = (first..first.saturating_add(by)).find(|key| !taken.contains(key))?;
            last = Some(key);
            out.push(key);
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "slots_tests.rs"]
mod tests;
