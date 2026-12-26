//! Known words of new objects: the test whether a new object's string still owns a block is
//! decided when the string is the constructor's own.
//!
//! A store to a string field releases the string it replaces: `old = (*p).name; (*p).name = …;
//! if (old.tag > 0) strDrop(&old)`. In a constructor the replaced string is the zero of the
//! object's fill, or a literal an earlier initializer stored (`Error`'s name under
//! `RangeError`'s): neither owns a block, so the test is false. LLVM doesn't see it: `old`'s
//! address is taken by the call in the untaken branch, so it stays in memory. A `new RangeError`
//! then costs two such tests and calls wherever a function throws one, which is enough to keep
//! small functions that check their argument from being inlined.
//!
//! While the object is private to the function (the walk of `fresh`), every byte stored in it is
//! known. A read of an integer whose value is known becomes that constant; for a copy of a whole
//! struct (`old`), the reads of its fields that follow in the same block do. `constfold` then
//! folds the test and its branch, and `dce` removes the copy nothing reads any more.
//!
//! Only the objects whose strings are copied out first, those of counted classes, are seen: where a
//! class isn't counted the string is released in place, through its address, which ends the walk.

use velt_vir::vir::{
    AggLayout, Callee, Const, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::fresh::access::{size, Access};
use crate::fresh::{walk, Observer, Pos, Shape};
use crate::heap_sroa::Allocator;
use crate::visit::{derefs, stmt_operands_mut, term_operands_mut};

/// Forward known integers of new objects in `func`; returns whether anything changed.
pub(crate) fn run(aggs: &[AggLayout], allocator: Option<Allocator>, func: &mut Function) -> bool {
    let Some(allocator) = allocator else {
        return false;
    };
    if !loads_struct(func) {
        return false;
    }
    let mut found = Vec::new();
    let shape = Shape::of(func);
    for block in &func.blocks {
        let Terminator::Call {
            callee: Callee::Extern(e),
            dest: Some(d),
            next,
            ..
        } = &block.term
        else {
            continue;
        };
        if *e == allocator.alloc && d.proj.is_empty() {
            let mut words = Words {
                aggs,
                func,
                zeros: Vec::new(),
                ints: Vec::new(),
                found: Vec::new(),
            };
            walk(aggs, func, &shape, d.local, next.0 as usize, &mut words);
            found.extend(words.found);
        }
    }
    let mut changed = false;
    for copy in &found {
        changed |= forward(func, &shape, copy);
    }
    changed
}

/// Whether some statement copies a whole struct out of memory: without one there is no replaced
/// string, and no walk is needed.
fn loads_struct(func: &Function) -> bool {
    (func.blocks.iter().flat_map(|b| &b.stmts)).any(|s| struct_load(func, s).is_some())
}

/// `dst = (*p)…` of a struct into a whole local: the local and the place.
fn struct_load<'a>(func: &Function, s: &'a Stmt) -> Option<(Local, &'a Place)> {
    match s {
        Stmt::Assign(d, Rvalue::Use(Operand::Copy(p)))
            if d.proj.is_empty()
                && matches!(p.proj.first(), Some(Proj::Deref(_)))
                && matches!(func.locals[d.local.0 as usize].ty, Ty::Agg(_)) =>
        {
            Some((d.local, p))
        }
        _ => None,
    }
}

/// A struct copied out of a new object, with the integer fields whose values are known.
struct Copied {
    at: Pos,
    /// The local that holds the copy.
    dst: Local,
    /// The pointer it was read through: into the new object, so a store through it changes no
    /// local.
    ptr: Local,
    fields: Vec<(u32, Ty, i128)>,
}

/// The observer of one walk: what is known of the object's bytes.
struct Words<'a> {
    aggs: &'a [AggLayout],
    func: &'a Function,
    /// Ranges that hold zeros.
    zeros: Vec<(i128, i128)>,
    /// Integers stored, by offset.
    ints: Vec<(i128, Ty, i128)>,
    found: Vec<Copied>,
}

impl Words<'_> {
    /// The bytes `lo..lo + len` hold something else now.
    fn forget(&mut self, lo: i128, len: i128) {
        let hi = lo + len;
        let mut kept = Vec::with_capacity(self.zeros.len() + 1);
        for &(a, b) in &self.zeros {
            kept.extend(
                [(a, b.min(lo)), (a.max(hi), b)]
                    .into_iter()
                    .filter(|(a, b)| a < b),
            );
        }
        self.zeros = kept;
        let aggs = self.aggs;
        (self.ints).retain(|&(off, ty, _)| off + size(aggs, ty) <= lo || hi <= off);
    }

    /// `value` is stored at `off` as a `ty`; anything but an integer constant stays unknown.
    fn put(&mut self, off: i128, ty: Ty, value: &Operand) {
        if let (Operand::Const(Const::Int(v), _), true) = (value, integer(ty)) {
            self.ints.push((off, ty, v.get()));
        }
    }

    /// The integer of type `ty` at `off`, if it is known.
    fn get(&self, off: i128, ty: Ty) -> Option<i128> {
        if !integer(ty) {
            return None;
        }
        let end = off + size(self.aggs, ty);
        if self.zeros.iter().any(|&(a, b)| a <= off && end <= b) {
            return Some(0);
        }
        (self.ints.iter())
            .find(|&&(o, t, _)| o == off && t == ty)
            .map(|&(_, _, v)| v)
    }
}

fn integer(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64
    )
}

impl Observer for Words<'_> {
    fn fill(&mut self, _: Pos, start: i128, byte: i128, len: i128) -> bool {
        self.forget(start, len);
        if byte == 0 {
            self.zeros.push((start, start + len));
        }
        true
    }

    fn store(&mut self, a: &Access, value: Option<&Rvalue>) -> bool {
        self.forget(a.lo, size(self.aggs, a.ty));
        match (value, a.ty) {
            (Some(Rvalue::Use(op)), ty) => self.put(a.lo, ty, op),
            (Some(Rvalue::Aggregate(id, ops)), Ty::Agg(ty)) if *id == ty => {
                let aggs = self.aggs;
                let fields = aggs.get(id.0 as usize).map_or(&[][..], |l| &l.fields[..]);
                for (&(ty, off), op) in fields.iter().zip(ops) {
                    self.put(a.lo + i128::from(off), ty, op);
                }
            }
            _ => {}
        }
        true
    }

    fn read(&mut self, at: Pos, _: &Place, a: &Access) -> bool {
        let (Ty::Agg(id), false) = (a.ty, a.through) else {
            return true;
        };
        let load = (self.func.blocks[at.0].stmts.get(at.1)).and_then(|s| struct_load(self.func, s));
        let (Some((dst, p)), Some(layout)) = (load, self.aggs.get(id.0 as usize)) else {
            return true;
        };
        let fields: Vec<_> = (layout.fields.iter().enumerate())
            .filter_map(|(k, &(ty, off))| {
                Some((k as u32, ty, self.get(a.lo + i128::from(off), ty)?))
            })
            .collect();
        if !fields.is_empty() && self.func.locals[dst.0 as usize].ty == a.ty {
            self.found.push(Copied {
                at,
                dst,
                ptr: p.local,
                fields,
            });
        }
        true
    }
}

/// Replace the reads of the copy's known fields after it in its block, up to the first statement
/// that may change the copy.
fn forward(func: &mut Function, shape: &Shape, copy: &Copied) -> bool {
    let taken = shape.taken(copy.dst);
    let mut changed = false;
    let mut swap = |op: &mut Operand| {
        let Operand::Copy(p) = op else { return };
        if p.local != copy.dst {
            return;
        }
        let [Proj::Field(k)] = p.proj[..] else { return };
        if let Some(&(_, ty, v)) = copy.fields.iter().find(|f| f.0 == k) {
            *op = Operand::Const(Const::int(v), ty);
            changed = true;
        }
    };
    let (b, i) = copy.at;
    let block = &mut func.blocks[b];
    for s in &mut block.stmts[i + 1..] {
        stmt_operands_mut(s, &mut swap);
        let keeps = match s {
            Stmt::Assign(d, _) => {
                // A store into the object itself, not through a pointer the object holds.
                let object = d.local == copy.ptr
                    && matches!(d.proj.first(), Some(Proj::Deref(_)))
                    && !d.proj[1..].iter().any(|p| matches!(p, Proj::Deref(_)));
                match derefs(d) {
                    // Any other pointer may point at the copy once its address is taken.
                    true => !taken || object,
                    false => d.local != copy.dst && d.local != copy.ptr,
                }
            }
            Stmt::MemCopy { .. } | Stmt::MemCopyDyn { .. } | Stmt::MemSet { .. } => !taken,
            Stmt::Nop => true,
        };
        if !keeps {
            return changed;
        }
    }
    term_operands_mut(&mut block.term, &mut swap);
    changed
}

#[cfg(test)]
mod tests;
