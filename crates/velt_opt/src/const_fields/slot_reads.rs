//! The reads of module constants that hold a known function (`slots`): their calls made direct, and
//! the copy of a function's code for what its environment holds.

use std::borrow::Cow;

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    Callee, Const, FuncId, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

use super::fields::Known;
use super::readonly::ReadOnly;
use super::slots::{lookup, slot_of, Made, Slots, STATE_FUNCTIONS};
use super::specialize::Specializations;
use crate::away::Away;
use crate::locals::Usage;
use crate::visit::{stmt_places, term_places, PlaceUse};

/// The locals of `func` that hold the address of a known field of its environment (its first
/// parameter), each with what is known there: for a copy of `func` that is called with an
/// environment as `known` says. `None` when `func` may change such a field or lets its environment
/// or such an address go anywhere it is not only read.
pub(super) fn env_pointers(
    func: &Function,
    known: &Known,
    ro: &ReadOnly,
) -> Option<Vec<(Local, Known)>> {
    const ENV: Local = Local(0);
    if func.params.first() != Some(&Ty::Ptr) {
        return None;
    }
    let mut ok = true;
    let mut pointers: Vec<(Local, Known)> = vec![];
    // The field of the environment a place names, if it is a known one.
    let field = |p: &Place| match p.proj.as_slice() {
        [Proj::Deref(Ty::Agg(a)), Proj::Field(f), ..] if *a == known.agg => {
            Some(known.nested.iter().any(|(k, _)| k == f))
        }
        // The environment read whole.
        [Proj::Deref(Ty::Agg(a))] if *a == known.agg => Some(true),
        _ => None,
    };
    for block in &func.blocks {
        for stmt in &block.stmts {
            if let Stmt::Assign(dst, Rvalue::AddrOf(p)) = stmt {
                if p.local == ENV && field(p) == Some(true) {
                    let path: Option<Vec<u32>> = (p.proj[1..].iter())
                        .map(|x| match x {
                            Proj::Field(f) => Some(*f),
                            _ => None,
                        })
                        .collect();
                    match path.and_then(|path| known.at_path(&path)) {
                        Some(k) if dst.proj.is_empty() => pointers.push((dst.local, k.clone())),
                        _ => ok = false,
                    }
                }
            }
            stmt_places(stmt, &mut |p, how| {
                if p.local == ENV {
                    ok &= match (field(p), how) {
                        (Some(_), PlaceUse::Read) => true,
                        (Some(known), PlaceUse::Write) => !known,
                        // A known field's address is looked at above; another's is its own matter.
                        (Some(_), PlaceUse::AddrOf) => p.proj.len() > 1,
                        (None, _) => false,
                    };
                }
            });
        }
        term_places(&block.term, &mut |p, how| {
            if p.local == ENV {
                ok &= matches!((field(p), how), (Some(_), PlaceUse::Read));
            }
        });
    }
    if !ok {
        return None;
    }
    if !pointers.is_empty() {
        let usage = Usage::of(func);
        let locals: Vec<Local> = pointers.iter().map(|(l, _)| *l).collect();
        let single = |l: &Local| usage.is_register(*l) && usage.get(*l).defs == 1;
        if !locals.iter().all(single) || ro.read_only_locals(func, &locals, true).contains(&false) {
            return None;
        }
    }
    Some(pointers)
}

/// Makes the calls of functions in known slots direct; returns whether anything changed. Functions
/// put away stay so.
pub(super) fn run(
    program: &mut Program,
    specs: &mut Specializations,
    ro: &ReadOnly,
    away: &mut Away,
) -> bool {
    let Some(mut slots) = specs.slots.take() else {
        return false;
    };
    let made = slots.made(program, away);
    let changed = !made.is_empty() && change(program, specs, ro, away, (&slots, &made));
    away.finish(program);
    specs.slots = Some(slots);
    changed
}

/// The calls of slots' functions in a function: the block, and the slot.
type Calls = Vec<(usize, u32)>;

/// [`run`] with what the slots hold.
fn change(
    program: &mut Program,
    specs: &mut Specializations,
    ro: &ReadOnly,
    away: &mut Away,
    (slots, made): (&Slots, &FxHashMap<u32, Made>),
) -> bool {
    // The functions that read known slots, each with its calls of their functions.
    let mut readers: Vec<(usize, Reads, Calls)> = vec![];
    // Per slot called so: whether a loop calls it, and from how many places.
    let mut wanted: FxHashMap<u32, (bool, u32)> = FxHashMap::default();
    for fi in 0..program.funcs.len() {
        let func = &program.funcs[fi];
        if func.symbol.starts_with(STATE_FUNCTIONS) || !func.has_body() {
            continue;
        }
        if away.calls_none(fi, &slots.lookups) {
            continue;
        }
        let whole = func.whole();
        let Some(reads) = Reads::of(&whole, slots, made) else {
            continue;
        };
        let calls = reads.calls(program, &whole, (slots, made));
        if !calls.is_empty() {
            let loops = crate::inline::loop_blocks(&whole);
            for (bi, slot) in &calls {
                let entry = wanted.entry(*slot).or_default();
                entry.0 |= loops[*bi];
                entry.1 += 1;
            }
        }
        readers.push((fi, reads, calls));
    }
    // The copies, for the slots called from a loop first, then from the most places, then as the
    // constants stand in the source: which ones the budget reaches is no chance.
    let mut target: FxHashMap<u32, FuncId> = FxHashMap::default();
    for slot in in_order(wanted) {
        let m = &made[&slot];
        let to = match &m.env {
            Some(known) => specs.clone_env(program, m.code, known, ro),
            // Nothing is called through an environment it doesn't have.
            None => Some(m.code),
        };
        if let Some(to) = to {
            target.insert(slot, to);
        }
    }
    let mut changed = false;
    for (fi, reads, calls) in readers {
        // One that was put away is taken out for the changes, and put away again.
        let was_away = match program.funcs[fi].whole() {
            Cow::Owned(whole) => {
                program.funcs[fi] = whole;
                true
            }
            Cow::Borrowed(_) => false,
        };
        let func = &mut program.funcs[fi];
        changed |= reads.rewrite(func, slots, made);
        for (bi, slot) in calls {
            let Some(to) = target.get(&slot) else {
                continue;
            };
            if let Terminator::Call { callee, .. } = &mut func.blocks[bi].term {
                changed |= *callee != Callee::Func(*to);
                *callee = Callee::Func(*to);
            }
        }
        if was_away {
            away.put(program, FuncId(fi as u32));
        }
    }
    changed
}

/// The slots in the order their functions get copies: per slot, whether a loop calls it and from
/// how many places it is called.
pub(super) fn in_order(wanted: FxHashMap<u32, (bool, u32)>) -> Vec<u32> {
    let mut order: Vec<(u32, (bool, u32))> = wanted.into_iter().collect();
    order.sort_by_key(|(slot, (in_loop, places))| (!*in_loop, std::cmp::Reverse(*places), *slot));
    order.into_iter().map(|(slot, _)| slot).collect()
}

/// The reads of known slots in a function.
struct Reads {
    /// The locals that hold the block, each asked for one slot, which is known.
    blocks: FxHashMap<Local, u32>,
}

impl Reads {
    fn of(func: &Function, slots: &Slots, made: &FxHashMap<u32, Made>) -> Option<Reads> {
        let mut blocks: FxHashMap<Local, Option<u32>> = FxHashMap::default();
        let mut defs: FxHashMap<Local, u32> = FxHashMap::default();
        for b in &func.blocks {
            if let Some((l, slot)) = lookup(&b.term, &slots.lookups) {
                *defs.entry(l).or_default() += 1;
                let slot = slot.filter(|s| made.contains_key(s));
                blocks
                    .entry(l)
                    .and_modify(|s| *s = s.filter(|s| Some(*s) == slot))
                    .or_insert(slot);
            }
        }
        if !blocks.values().any(Option::is_some) {
            return None;
        }
        // Nothing else gives the local a value, and nothing has its address.
        let usage = Usage::of(func);
        let blocks: FxHashMap<Local, u32> = (blocks.into_iter())
            .filter_map(|(l, slot)| {
                let u = usage.get(l);
                let only = u.defs == defs[&l] && u.partial_defs == 0 && !u.address_taken;
                Some((l, slot.filter(|_| only)?))
            })
            .collect();
        (!blocks.is_empty()).then_some(Reads { blocks })
    }

    /// `(*block as state).slot.part`, the code (0) or the environment (1) of the function in a
    /// known slot: the slot.
    fn part_of(&self, place: &Place, slots: &Slots, part: u32) -> Option<u32> {
        let slot = *self.blocks.get(&place.local)?;
        match slot_of(place, slots.block)? {
            (s, [Proj::Field(f)]) if s == slot && *f == part => Some(slot),
            _ => None,
        }
    }

    /// A copy of a known slot's value is a closure of its function: handed on, it is one of known
    /// code to the function it is given to (`specialize`). A read of the code alone stays a read:
    /// its call is made direct only where it goes to a copy ([`Self::redirect`]), since a direct
    /// call of the function as it is would be inlined wherever a loop calls it, its calls through
    /// the environment with it (a program of 500 such constants took half as long again to build).
    fn rewrite(&self, func: &mut Function, slots: &Slots, made: &FxHashMap<u32, Made>) -> bool {
        let mut changed = false;
        for block in &mut func.blocks {
            for stmt in &mut block.stmts {
                let Stmt::Assign(_, rv) = stmt else { continue };
                let Rvalue::Use(Operand::Copy(from)) = rv else {
                    continue;
                };
                let Some(slot) = self.blocks.get(&from.local) else {
                    continue;
                };
                if slot_of(from, slots.block) != Some((*slot, &[])) {
                    continue;
                }
                let m = &made[slot];
                let mut env = from.clone();
                env.proj = (env.proj.iter().cloned()).chain([Proj::Field(1)]).collect();
                let code = Operand::Const(Const::Func(m.code), Ty::Ptr);
                *rv = Rvalue::Aggregate(m.closure, vec![code, Operand::Copy(env)]);
                changed = true;
            }
        }
        changed
    }

    /// The calls of a known slot's function with that slot's environment, which may go to the copy
    /// of the function made for what the environment holds: the block, and the slot.
    fn calls(
        &self,
        program: &Program,
        func: &Function,
        (slots, made): (&Slots, &FxHashMap<u32, Made>),
    ) -> Vec<(usize, u32)> {
        // The locals that are a known slot's environment, and those that are a function, each by its
        // one definition.
        let usage = Usage::of(func);
        let single = |l: Local| usage.is_register(l) && usage.get(l).defs == 1;
        let mut envs: FxHashMap<Local, u32> = FxHashMap::default();
        let mut codes: FxHashMap<Local, FuncId> = FxHashMap::default();
        for block in &func.blocks {
            for stmt in &block.stmts {
                let Stmt::Assign(dst, Rvalue::Use(from)) = stmt else {
                    continue;
                };
                if !dst.proj.is_empty() || !single(dst.local) {
                    continue;
                }
                match from {
                    Operand::Copy(p) => {
                        if let Some(slot) = self.part_of(p, slots, 1) {
                            envs.insert(dst.local, slot);
                        } else if let Some(slot) = self.part_of(p, slots, 0) {
                            codes.insert(dst.local, made[&slot].code);
                        }
                    }
                    Operand::Const(Const::Func(f), _) => drop(codes.insert(dst.local, *f)),
                    Operand::Const(..) => {}
                }
            }
        }
        // The calls to change: the block, and the slot whose function it calls with its environment.
        let mut calls: Vec<(usize, u32)> = vec![];
        for (bi, block) in func.blocks.iter().enumerate() {
            let Terminator::Call { callee, args, .. } = &block.term else {
                continue;
            };
            let slot = match args.first() {
                Some(Operand::Copy(p)) if p.proj.is_empty() => envs.get(&p.local).copied(),
                Some(Operand::Copy(p)) => self.part_of(p, slots, 1),
                _ => None,
            };
            let Some((slot, m)) = slot.map(|s| (s, &made[&s])) else {
                continue;
            };
            let (code, through) = match callee {
                Callee::Func(f) => (Some(*f), None),
                Callee::Ptr(through) => {
                    let code = match &through.target {
                        Operand::Const(Const::Func(f), _) => Some(*f),
                        Operand::Copy(p) if p.proj.is_empty() => codes.get(&p.local).copied(),
                        Operand::Copy(p) => self.part_of(p, slots, 0).map(|s| made[&s].code),
                        _ => None,
                    };
                    (code, Some((&through.params, through.ret)))
                }
                Callee::Extern(_) => (None, None),
            };
            let target = &program.funcs[m.code.0 as usize];
            let fits = through.is_none_or(|(ps, ret)| *ps == target.params && ret == target.ret);
            if code == Some(m.code) && (m.env.is_some() || m.bare) && fits {
                calls.push((bi, slot));
            }
        }
        calls
    }
}
