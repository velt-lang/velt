//! Copies of the texts of `frozen` params (`frozen::texts`), borrowed whatever runs meanwhile.
//!
//! Nothing changes the bytes of a `frozen` param's
//! pointee during the call (vir.rs invariant 9): the string there keeps its words, so also its
//! reference, and a buffer that a second reference reads is never written. Its text stays
//! as it is until this function returns or unwinds, whatever runs in between. For a family whose
//! every source is such a string, no call or store counts as a change of the source, and:
//! - a member may be handed to a function that borrows it (its param is `readonly` and `frozen`),
//!   which takes a reference of its own of what it keeps, as of any borrowed argument;
//! - words of static strings may join (`s ?? "-"`): their drop does nothing;
//! - a call may write a member through its out-pointer (`made`): `escapeHtml(s)`, inlined, is `s`
//!   where there is nothing to escape and a new string elsewhere. The new one is the family's to
//!   drop, so a flag set before that call decides at each drop. It is one flag for the family,
//!   which therefore gets at most one value a run: none of its clones and such calls may
//!   reach another.
//!
//! The params of a function are its own only until it is inlined, so the inliner runs the pass on
//! each function it inlined something into (`run_frozen`), as it does `frozen`.

use velt_vir::vir::{
    BlockId, Callee, Const, Function, Local, LocalDecl, Operand, ParamAttrs, Place, Program,
    Rvalue, Stmt, Terminator, Ty, STR_AGG,
};

use super::{apply, zeros, Cx, Edit, Family};
use crate::noalias::add_block;
use crate::srclocs::push_stmt;
use crate::visit::successors;

/// What functions promise about the strings whose addresses they are handed, by function: a bit
/// for each of the first 64 params.
#[derive(Default)]
pub(super) struct Lent {
    /// Only read, and unchanged during the call.
    borrows: Vec<u64>,
    /// The slot of the string the function returns, empty before the call.
    makes: Vec<u64>,
}

impl Lent {
    pub(super) fn of(program: &Program) -> Lent {
        let text = u64::from(program.aggs[STR_AGG.0 as usize].size);
        let bits = |f: &Function, is: &dyn Fn(ParamAttrs) -> bool| {
            (0..f.params.len().min(64))
                .filter(|&i| f.params[i] == Ty::Ptr && f.ret != Ty::Ptr && is(f.param_attr(i)))
                .fold(0u64, |all, i| all | 1 << i)
        };
        let each =
            |is: &dyn Fn(ParamAttrs) -> bool| program.funcs.iter().map(|f| bits(f, is)).collect();
        Lent {
            borrows: each(&|a| a.readonly && a.frozen && a.dereferenceable == text),
            // A string changed in place gets no `noalias` (velt_vir `param_attrs`).
            makes: each(&|a| a.noalias && !a.readonly && !a.frozen && a.dereferenceable == text),
        }
    }

    fn has(bits: &[u64], callee: &Callee, arg: usize) -> bool {
        match callee {
            Callee::Func(f) => {
                arg < 64 && bits.get(f.0 as usize).is_some_and(|b| b >> arg & 1 == 1)
            }
            _ => false,
        }
    }
}

/// A family with calls that make its string (`Family::made`).
pub(super) struct Flag {
    pub(super) made: Vec<usize>,
    pub(super) edits: Vec<Edit>,
}

/// Applies the edits of a family whose string may be one a call made: a new flag is set before
/// each of those calls, and where it is set, a drop stays the drop. Returns the statement that
/// clears the flag, for the function's entry.
pub(super) fn flagged(func: &mut Function, f: Flag) -> Stmt {
    func.locals.push(LocalDecl::new(Ty::Bool, None));
    let flag = Local(func.locals.len() as u32 - 1);
    let set = |v| {
        let v = Operand::Const(Const::Bool(v), Ty::Bool);
        Stmt::Assign(Place::local(flag), Rvalue::Use(v))
    };
    for block in f.made {
        push_stmt(func, block, set(true), None);
    }
    for e in f.edits {
        let Edit::Zero { block, m } = e else {
            apply(func, e);
            continue;
        };
        let Terminator::Call { next, .. } = func.blocks[block].term else {
            panic!("ICE: borrowed_copies edits a call that is gone");
        };
        let zero = add_block(func, zeros(m).collect(), Terminator::Goto(next));
        let old = std::mem::replace(&mut func.blocks[block].term, Terminator::Unreachable);
        let drop = add_block(func, vec![], old);
        func.blocks[block].term = Terminator::Branch {
            cond: Operand::Copy(Place::local(flag)),
            then: drop,
            els: zero,
        };
    }
    set(false)
}

impl Cx<'_> {
    /// Whether a run of the function gives the family at most one string that isn't static: no
    /// clone and no call that makes one reaches another, or itself again.
    pub(super) fn one_value(&self, f: &Family) -> bool {
        let mut gives = f.made.clone();
        gives.extend(f.edits.iter().filter_map(|e| match e {
            Edit::Copy { block, .. } => Some(*block),
            _ => None,
        }));
        let mut seen = vec![false; self.func.blocks.len()];
        let next = |b: usize| successors(&self.func.blocks[b].term);
        let mut work: Vec<BlockId> = gives.iter().flat_map(|&b| next(b)).collect();
        while let Some(BlockId(b)) = work.pop() {
            if !std::mem::replace(&mut seen[b as usize], true) {
                work.extend(next(b as usize));
            }
        }
        !gives.iter().any(|&b| seen[b])
    }

    /// Whether `rv` gives a word of a static string: a constant, or a register that only ever
    /// holds one.
    pub(super) fn static_word(&self, rv: &Rvalue) -> bool {
        let op = match rv {
            Rvalue::Use(op) | Rvalue::Cast(op, _) => op,
            _ => return false,
        };
        match op {
            Operand::Const(..) => true,
            Operand::Copy(p) => {
                p.proj.is_empty()
                    && self.usage.is_register(p.local)
                    && p.local.0 as usize >= self.func.params.len()
                    && self.usage.get(p.local).defs == 1
                    && self.func.blocks.iter().flat_map(|b| &b.stmts).any(|s| {
                        matches!(s, Stmt::Assign(d, Rvalue::Use(Operand::Const(..)) | Rvalue::Cast(Operand::Const(..), _))
                            if d.proj.is_empty() && d.local == p.local)
                    })
            }
        }
    }

    /// A call with `marked` arguments that hold family values, of a function that is not known
    /// to only read: whether it borrows them, or makes a member's string (then the one
    /// marked argument is the slot it fills).
    pub(super) fn handed(
        &self,
        f: &mut Family,
        bi: usize,
        callee: &Callee,
        args: &[Operand],
        marked: &[bool],
    ) -> bool {
        if self.views {
            return false;
        }
        let member = |i: usize| {
            self.addr_of_local(&args[i])
                .is_some_and(|m| f.members.contains(&m))
        };
        let mut of = (0..args.len()).filter(|&i| marked[i]);
        let lent = &self.rt.lent;
        if (of.clone()).all(|i| member(i) && Lent::has(&lent.borrows, callee, i)) {
            f.needs_frozen = true;
            return true;
        }
        let slot = of.next().filter(|_| of.next().is_none());
        let made = slot.is_some_and(|i| member(i) && Lent::has(&lent.makes, callee, i));
        if made {
            f.needs_frozen = true;
            f.made.push(bi);
        }
        made
    }
}
