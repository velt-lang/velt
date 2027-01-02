//! Small structs out of the `V128` they were returned in. A function returns a `struct` of at
//! most 16 bytes as the `V128` of its bytes, through a 16-byte slot on each side of the call
//! (velt_vir `lower/ret_abi.rs`, `RegRet`). Once the callee is inlined there is no register left
//! to return in, only the round trip:
//!
//! ```text
//! _p = &(_s as Vec2);  (_s as Vec2) = Vec2 { _a, _b };  _v = (*_p as v128)
//! _q = &_t;            (*_q as v128) = _v;              _x = (*_q as Vec2).0
//! ```
//!
//! No slot can be split into its fields, as each is written as one type and read as another.
//! LLVM looks through that; Cranelift did not, and a sum kept in such a struct went through the
//! stack in every iteration, as two 8-byte stores and one 16-byte load (#5198). (It now keeps a
//! struct of up to four numbers in registers, velt_codegen_cl `function/fields.rs`, but the round
//! trip would still pack and unpack a vector, and hide the fields from this crate's passes.)
//!
//! This pass retypes the slots and the `V128` values between them as the struct:
//!
//! ```text
//! _s = Vec2 { _a, _b };  _v = _s;  _t = _v;  _x = _t.0
//! ```
//!
//! which `sroa` splits. It works on groups: slots and `V128` locals that are copied into each
//! other. A group is retyped only if every use of it is one of:
//! - the whole 16 bytes copied between two members;
//! - a place in a slot viewed as a struct, the same struct for the whole group;
//! - the address of a slot, in a pointer that is only dereferenced in those two ways.
//!
//! So a value that is still returned by a call, passed to one, or used by a SIMD operation keeps
//! its group as it is, and so does a slot whose address goes anywhere else. A struct smaller than
//! the slot, or with padding, loses only bytes that no field holds.

#[cfg(test)]
mod tests;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{
    AggId, AggLayout, Function, Local, Operand, Place, Proj, ProjPath, Rvalue, Stmt, Ty,
};

use crate::locals::Usage;
use crate::srclocs::rewrite_stmts;
use crate::sroa::fields_cover;
use crate::visit::{places_mut, stmt_places, term_places, PlaceUse};

/// Retype the struct slots of `func`; returns whether anything changed.
pub(crate) fn run(aggs: &[AggLayout], func: &mut Function) -> bool {
    let Some(members) = Members::of(aggs, func) else {
        return false;
    };
    let types = groups(aggs, func, &members);
    if types.is_empty() {
        return false;
    }
    // The pointers to the slots are dead once the places through them name the slots.
    let dead = |l: Local| (members.pointers.get(&l)).is_some_and(|slot| types.contains_key(slot));
    for bi in 0..func.blocks.len() {
        rewrite_stmts(func, bi, |s, out| match &s {
            Stmt::Assign(dst, Rvalue::AddrOf(_)) if dst.proj.is_empty() && dead(dst.local) => {}
            _ => out.push(s),
        });
    }
    places_mut(func, &mut |p| {
        let Some((member, _)) = members.view(p) else {
            return;
        };
        if types.contains_key(&member) {
            let rest = match p.proj.as_slice() {
                // `_s.0`, `*_p as v128`: the whole value.
                [Proj::Field(_)] | [Proj::Deref(Ty::V128)] => ProjPath::new(),
                [] => ProjPath::new(),
                [_, rest @ ..] => ProjPath::from(rest),
            };
            *p = Place {
                local: member,
                proj: rest,
            };
        }
    });
    for (l, agg) in types {
        func.locals[l.0 as usize].ty = Ty::Agg(agg);
    }
    true
}

/// How a place uses a member of a group.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// All 16 bytes, as a `V128`.
    Whole,
    /// The slot as this struct, or a place inside it.
    Struct(AggId),
    /// Anything else.
    Other,
}

/// The locals a group can be made of.
struct Members {
    slots: FxHashSet<Local>,
    /// `V128` locals whose address is never taken.
    values: FxHashSet<Local>,
    /// Pointers that only ever hold the address of one slot.
    pointers: FxHashMap<Local, Local>,
}

impl Members {
    /// The members of `func`, or `None` when it has no slot (most functions).
    fn of(aggs: &[AggLayout], func: &Function) -> Option<Members> {
        let params = func.params.len();
        let locals = || (func.locals.iter().enumerate().skip(params)).map(|(i, d)| (i, d.ty));
        let slots: FxHashSet<Local> = locals()
            .filter(|(_, ty)| matches!(ty, Ty::Agg(id) if is_slot(aggs, *id)))
            .map(|(i, _)| Local(i as u32))
            .collect();
        if slots.is_empty() {
            return None;
        }
        let usage = Usage::of(func);
        let values = locals()
            .filter(|(_, ty)| *ty == Ty::V128)
            .map(|(i, _)| Local(i as u32))
            .filter(|l| usage.is_register(*l))
            .collect();
        let mut pointers = FxHashMap::default();
        for s in func.blocks.iter().flat_map(|b| &b.stmts) {
            let Stmt::Assign(dst, Rvalue::AddrOf(target)) = s else {
                continue;
            };
            let p = dst.local;
            let of_slot = slots.contains(&target.local)
                && matches!(target.proj.as_slice(), [] | [Proj::Cast(_)]);
            if of_slot
                && dst.proj.is_empty()
                && (p.0 as usize) >= params
                && usage.is_register(p)
                && usage.get(p).defs == 1
            {
                pointers.insert(p, target.local);
            }
        }
        Some(Members {
            slots,
            values,
            pointers,
        })
    }

    /// The member `p` names, directly or through a pointer to it, and how; `None` for a place
    /// that has nothing to do with one.
    fn view(&self, p: &Place) -> Option<(Local, View)> {
        let l = p.local;
        if self.values.contains(&l) {
            let whole = p.proj.is_empty();
            return Some((l, if whole { View::Whole } else { View::Other }));
        }
        if self.slots.contains(&l) {
            return Some(match p.proj.as_slice() {
                [Proj::Field(0)] => (l, View::Whole),
                [Proj::Cast(s), ..] => (l, View::Struct(*s)),
                _ => (l, View::Other),
            });
        }
        let &slot = self.pointers.get(&l)?;
        Some(match p.proj.as_slice() {
            [Proj::Deref(Ty::V128)] => (slot, View::Whole),
            [Proj::Deref(Ty::Agg(s)), ..] => (slot, View::Struct(*s)),
            _ => (slot, View::Other),
        })
    }
}

/// Whether `id` is laid out as the 16-byte slot: one `V128` and nothing else.
fn is_slot(aggs: &[AggLayout], id: AggId) -> bool {
    (aggs.get(id.0 as usize)).is_some_and(|a| a.size == 16 && a.fields == [(Ty::V128, 0)])
}

/// The struct each member of a group that can be retyped becomes.
fn groups(aggs: &[AggLayout], func: &Function, members: &Members) -> FxHashMap<Local, AggId> {
    let mut sets = Sets::default();
    let mut structs: Vec<(Local, AggId)> = vec![];
    let mut bad: Vec<Local> = vec![];
    // A use that is not a copy between two members.
    let mut single = |p: &Place, use_: PlaceUse| match members.view(p) {
        None => {}
        Some((l, View::Struct(s))) if !matches!(use_, PlaceUse::AddrOf) => structs.push((l, s)),
        Some((l, _)) => bad.push(l),
    };
    for block in &func.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(dst, rv) = s {
                match rv {
                    Rvalue::Use(Operand::Copy(src)) => {
                        if let (Some((d, View::Whole)), Some((v, View::Whole))) =
                            (members.view(dst), members.view(src))
                        {
                            sets.join(d, v);
                            continue;
                        }
                    }
                    Rvalue::AddrOf(_)
                        if dst.proj.is_empty() && members.pointers.contains_key(&dst.local) =>
                    {
                        continue
                    }
                    _ => {}
                }
            }
            stmt_places(s, &mut single);
        }
        term_places(&block.term, &mut single);
    }
    let bad: FxHashSet<Local> = bad.into_iter().map(|l| sets.root(l)).collect();
    // Per group the struct it is viewed as, `None` when there are several.
    let mut viewed: FxHashMap<Local, Option<AggId>> = FxHashMap::default();
    for (l, s) in structs {
        let seen = viewed.entry(sets.root(l)).or_insert(Some(s));
        if *seen != Some(s) {
            *seen = None;
        }
    }
    (members.slots.iter().chain(&members.values))
        .filter_map(|&l| {
            let root = sets.root(l);
            let agg = viewed.get(&root).copied().flatten()?;
            let layout = aggs.get(agg.0 as usize)?;
            (!bad.contains(&root) && layout.size <= 16 && fields_cover(aggs, layout))
                .then_some((l, agg))
        })
        .collect()
}

/// Disjoint sets of locals.
#[derive(Default)]
struct Sets(FxHashMap<Local, Local>);

impl Sets {
    fn root(&self, mut l: Local) -> Local {
        while let Some(&up) = self.0.get(&l) {
            l = up;
        }
        l
    }

    fn join(&mut self, a: Local, b: Local) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.0.insert(a, b);
        }
    }
}
