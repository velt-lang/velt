//! The hash of a literal key, worked out here: `r["id"]`, `m.get("a longer name")`.
//!
//! Every `Map` method hashes its key (`hash(key)`, std's `strHash`, std/lang/hooks/str_key.velt), which
//! stays a call. Once the method is inlined where the key is a literal, the string hashed is a local
//! whose words name the literal's static text, and the call gives one number.
//!
//! A call of `strHash` is replaced where its argument is the address of a local string that holds
//! nothing but one literal: each write of the local stores that literal's words, or zeroes them where the
//! string is given up, and its address goes only to who reads through it (a param marked `readonly`),
//! to std's `strClone` as the source, and to std's `strDrop`. (A string that was given up is never hashed.)
//!
//! It runs after `map_probe`, which tells two probes with one key by the calls.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{
    Callee, Const, FuncId, Function, Local, Operand, Place, Program, Rvalue, StaticData, StaticId,
    Stmt, Terminator, Ty, STR_AGG,
};

use crate::srclocs::push_stmt;
use crate::str_hooks::StrHook;
use crate::visit::{derefs, stmt_places, term_places, PlaceUse};

/// What the pass knows of the program.
pub(crate) struct Hashes {
    hash: FxHashSet<FuncId>,
    /// By function, a bit for each of its first 64 params that is `readonly`.
    readonly: Vec<u64>,
    clone: StrHook,
    drop: StrHook,
}

impl Hashes {
    pub(crate) fn find(program: &Program) -> Hashes {
        let symbol = velt_vir::mangle::mangle(velt_vir::math::STR_HASH);
        let is = |f: &Function| {
            let tail = f.symbol.strip_prefix(symbol.as_str());
            f.params == [Ty::Ptr] && tail.is_some_and(|t| t.is_empty() || t.starts_with("_L"))
        };
        let readonly = |f: &Function| {
            let its = f.param_attrs.iter().take(64).enumerate();
            its.fold(0, |bits, (i, a)| bits | u64::from(a.readonly) << i)
        };
        Hashes {
            hash: (program.funcs.iter().zip(0..))
                .filter(|(f, _)| is(f))
                .map(|(_, i)| FuncId(i))
                .collect(),
            readonly: program.funcs.iter().map(readonly).collect(),
            clone: StrHook::clone_of(program),
            drop: StrHook::drop_of(program),
        }
    }

    fn is_hash(&self, t: &Terminator) -> bool {
        matches!(t, Terminator::Call { callee: Callee::Func(f), .. } if self.hash.contains(f))
    }

    /// Does `callee` leave the string alone that its argument `i` is the address of, or give it up?
    fn only_reads(&self, callee: &Callee, i: usize) -> bool {
        self.drop.matches(callee)
            || i == 0 && self.clone.matches(callee)
            || matches!(callee, Callee::Func(f)
                if self.hash.contains(f)
                    || i < 64 && self.readonly.get(f.0 as usize).is_some_and(|b| b >> i & 1 == 1))
    }
}

/// The text of a literal: its static and its length in bytes.
type Text = (StaticId, usize);

/// What is written to a local.
#[derive(Default)]
struct Facts {
    /// The locals written once, as a whole, with what.
    once: FxHashMap<Local, Option<Rvalue>>,
}

impl Facts {
    fn of(func: &Function) -> Facts {
        let mut once: FxHashMap<Local, Option<Rvalue>> = FxHashMap::default();
        let mut note = |p: &Place, v: Option<&Rvalue>| {
            if !derefs(p) {
                let v = v.filter(|_| p.proj.is_empty()).cloned();
                let first = !once.contains_key(&p.local);
                once.insert(p.local, v.filter(|_| first));
            }
        };
        for (i, _) in func.params.iter().enumerate() {
            note(&Place::local(Local(i as u32)), None);
        }
        for b in &func.blocks {
            for s in &b.stmts {
                if let Stmt::Assign(p, v) = s {
                    note(p, Some(v));
                }
            }
            if let Terminator::Call { dest: Some(d), .. } = &b.term {
                note(d, None);
            }
        }
        Facts { once }
    }

    fn value(&self, l: Local) -> Option<&Rvalue> {
        self.once.get(&l)?.as_ref()
    }

    /// The local string whose address `arg` is.
    fn pointee(&self, arg: &Operand) -> Option<Local> {
        match arg {
            Operand::Copy(p) if p.proj.is_empty() => match self.value(p.local)? {
                Rvalue::AddrOf(s) if s.proj.is_empty() => Some(s.local),
                _ => None,
            },
            _ => None,
        }
    }

    /// The literal whose words `v` is.
    fn literal(&self, v: &Rvalue) -> Option<Text> {
        let Rvalue::Aggregate(STR_AGG, words) = v else {
            return None;
        };
        let [at, len, Operand::Const(Const::Int(owner), _)] = words.as_slice() else {
            return None;
        };
        let Operand::Const(Const::Int(len), _) = len else {
            return None;
        };
        let at = match at {
            Operand::Copy(p) if p.proj.is_empty() => match self.value(p.local)? {
                // (A word of a string is a number.)
                Rvalue::Use(x) | Rvalue::Cast(x, Ty::U64) => x,
                _ => return None,
            },
            x => x,
        };
        match at {
            Operand::Const(Const::Static(s), _) if owner.get() == 0 => {
                Some((*s, len.get() as u64 as u32 as usize))
            }
            _ => None,
        }
    }
}

/// Is `v` the zero a word is given when its string is given up?
fn is_zero(v: &Rvalue) -> bool {
    matches!(v, Rvalue::Use(Operand::Const(Const::Int(n), _)) if n.get() == 0)
}

/// Whether anything changed.
pub(crate) fn run(hashes: &Hashes, statics: &[StaticData], func: &mut Function) -> bool {
    if !func.blocks.iter().any(|b| hashes.is_hash(&b.term)) {
        return false;
    }
    let facts = Facts::of(func);
    let hashed = |t: &Terminator| match t {
        Terminator::Call { args, .. } if hashes.is_hash(t) => facts.pointee(args.first()?),
        _ => None,
    };
    let keys: FxHashSet<Local> = func.blocks.iter().filter_map(|b| hashed(&b.term)).collect();
    if keys.is_empty() {
        return false;
    }
    let texts = texts(hashes, &facts, func, &keys);
    let found: Vec<(usize, u64)> = (func.blocks.iter().enumerate())
        .filter_map(|(i, b)| {
            let (s, len) = *texts.get(&hashed(&b.term)?)?;
            Some((i, hash(text(statics, s, len)?)))
        })
        .collect();
    for &(b, h) in &found {
        let Terminator::Call { dest, next, .. } = &mut func.blocks[b].term else {
            continue;
        };
        let (dest, next) = (dest.take(), *next);
        if let Some(d) = dest {
            let h = Rvalue::Use(Operand::Const(Const::int(i128::from(h)), Ty::U64));
            let loc = func.term_loc(b);
            push_stmt(func, b, Stmt::Assign(d, h), loc);
        }
        func.blocks[b].term = Terminator::Goto(next);
    }
    !found.is_empty()
}

/// The locals of `keys` that hold one literal alone (module docs).
fn texts(
    hashes: &Hashes,
    facts: &Facts,
    func: &Function,
    keys: &FxHashSet<Local>,
) -> FxHashMap<Local, Text> {
    // Each address of one, by the local that holds it.
    let holds = |l: Local| facts.pointee(&Operand::Copy(Place::local(l)));
    let mut out: FxHashMap<Local, Option<Text>> = FxHashMap::default();
    let mut lost: FxHashSet<Local> = FxHashSet::default();
    for b in &func.blocks {
        for s in &b.stmts {
            stmt_places(s, &mut |p, how| match how {
                PlaceUse::Read if p.proj.is_empty() => lost.extend(holds(p.local)),
                PlaceUse::Write if derefs(p) => lost.extend(holds(p.local)),
                // (Only an address in a local of its own is followed.)
                PlaceUse::AddrOf if derefs(p) => lost.extend(holds(p.local)),
                PlaceUse::AddrOf if keys.contains(&p.local) => {
                    let Stmt::Assign(at, _) = s else { return };
                    if !at.proj.is_empty() || holds(at.local) != Some(p.local) {
                        lost.insert(p.local);
                    }
                }
                _ => {}
            });
            let Stmt::Assign(p, v) = s else { continue };
            if derefs(p) || !keys.contains(&p.local) {
                continue;
            }
            match facts.literal(v).filter(|_| p.proj.is_empty()) {
                Some(t) => {
                    let known = out.entry(p.local).or_insert(Some(t));
                    if *known != Some(t) {
                        lost.insert(p.local);
                    }
                }
                None if is_zero(v) && !p.proj.is_empty() => {}
                None => _ = lost.insert(p.local),
            }
        }
        if let Terminator::Call {
            callee, args, dest, ..
        } = &b.term
        {
            for (i, a) in args.iter().enumerate() {
                if !hashes.only_reads(callee, i) {
                    lost.extend(facts.pointee(a));
                }
            }
            lost.extend(dest.iter().filter(|d| !derefs(d)).map(|d| d.local));
            lost.extend(
                dest.iter()
                    .filter(|d| derefs(d))
                    .filter_map(|d| holds(d.local)),
            );
        } else {
            term_places(&b.term, &mut |p, _| {
                if p.proj.is_empty() {
                    lost.extend(holds(p.local));
                }
            });
        }
    }
    out.retain(|l, _| !lost.contains(l));
    out.into_iter().filter_map(|(l, t)| Some((l, t?))).collect()
}

/// The `len` bytes of text of the static `s`, where they are known here.
fn text(statics: &[StaticData], s: StaticId, len: usize) -> Option<&[u8]> {
    let data = statics.get(s.0 as usize)?;
    let known =
        data.mutable.is_none() && data.relocs.is_empty() && !data.c_global && !data.position;
    data.bytes.get(..len).filter(|_| known)
}

/// std's `strHash` of a string with these bytes, bit for bit (std/lang/hooks/str_key.velt `hashAt`;
/// `lang/literal_key_hash` compares the two).
fn hash(bytes: &[u8]) -> u64 {
    const SEED: u64 = 0x243f_6a88_85a3_08d3;
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut h = SEED ^ (bytes.len() as u64).wrapping_mul(K);
    for part in bytes.chunks(8) {
        let mut word = [0; 8];
        word[..part.len()].copy_from_slice(part);
        let x = (h ^ u64::from_le_bytes(word)).wrapping_mul(K);
        h = x.rotate_left(29);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ h >> 33
}

#[cfg(test)]
#[path = "literal_hash_tests.rs"]
mod tests;
