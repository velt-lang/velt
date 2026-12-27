//! The one vtable word that is written after the construction (rt_abi.md "The vtable word"): an
//! object whose dispose has run while something holds it gets its class's second table, which is
//! the class's but for its drop, `_Gobjdropdisposed_<class>`, the one without the dispose
//! (velt_vir `glue/dispose_keeps.rs`). A program has such tables only for the classes it disposes of
//! so.
//!
//! What `devirt` may still take for the class's own table `S` of an object it knows:
//! - every slot but the drop's is the same in both tables, so a read for a method's call is `S`;
//! - the drop's is `S`'s where the function gives the object to no call but its drop: nothing
//!   else can dispose of it, and a drop calls it once the last reference is gone. Methods made
//!   direct are inlined by the next round, and the drop is looked at again then: a method that
//!   disposes of its object stores the second table in the open, and the object has no one table.

use rustc_hash::FxHashSet;
use velt_vir::vir::{
    BinOp, Callee, Const, Function, Local, Operand, Place, Program, Proj, Rvalue, StaticId, Stmt,
    Terminator, Ty,
};

use crate::visit::{stmt_places, term_places, PlaceUse};

const DROP: &str = "_Gobjdrop_";
const DROP_DISPOSED: &str = "_Gobjdropdisposed_";

/// A class's table whose objects may get the class's second one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Changing {
    pub table: StaticId,
    /// The byte offset of its drop.
    drop: u32,
}

/// The tables of `program` whose objects may get a second one.
pub(crate) fn changing(program: &Program) -> Vec<Changing> {
    let name = |c: &Const| match c {
        Const::Func(f) => program.funcs.get(f.0 as usize).map(|f| f.symbol.as_str()),
        _ => None,
    };
    let slots = || {
        (program.statics.iter().enumerate()).flat_map(|(i, s)| {
            (s.relocs.iter()).filter_map(move |(at, c)| Some((StaticId(i as u32), *at, name(c)?)))
        })
    };
    if !(program.funcs.iter()).any(|f| f.symbol.starts_with(DROP_DISPOSED)) {
        return vec![];
    }
    let disposed: FxHashSet<&str> = slots()
        .filter_map(|(_, _, f)| f.strip_prefix(DROP_DISPOSED))
        .collect();
    slots()
        .filter(|(_, _, f)| f.strip_prefix(DROP).is_some_and(|c| disposed.contains(c)))
        .map(|(table, drop, _)| Changing { table, drop })
        .collect()
}

/// Which reads of the first field of `func`'s objects of a [`Changing`] table are that table
/// (module docs).
pub(super) struct Reads<'f> {
    /// Per local: its one definition, of a local assigned once and never by its address.
    defs: Vec<Option<&'f Rvalue>>,
    /// Per such local: where it is read (a terminator: `None`), and through which place.
    uses: Vec<Vec<(Option<&'f Stmt>, Place)>>,
    drop: i128,
    /// The object is given to no call but its drop.
    only_dropped: bool,
}

impl<'f> Reads<'f> {
    /// `first`: is the place an object's first field? `ours`: does the local hold an object?
    pub(super) fn of(
        func: &'f Function,
        of: Changing,
        first: &impl Fn(&Place) -> bool,
        ours: &impl Fn(Local) -> bool,
    ) -> Reads<'f> {
        let n = func.locals.len();
        let (mut defs, mut writes) = (vec![None; n], vec![0u32; n]);
        let mut uses = vec![vec![]; n];
        // The parameters are the first locals.
        writes[..func.params.len()].fill(2);
        let mut see = |s: Option<&'f Stmt>, p: &Place, how: PlaceUse| {
            let l = p.local.0 as usize;
            match how {
                PlaceUse::Write if p.proj.is_empty() => writes[l] += 1,
                PlaceUse::Read => uses[l].push((s, p.clone())),
                _ => writes[l] += 2,
            }
        };
        for b in &func.blocks {
            for s in &b.stmts {
                if let Stmt::Assign(d, rv) = s {
                    if d.proj.is_empty() {
                        defs[d.local.0 as usize] = Some(rv);
                    }
                }
                stmt_places(s, &mut |p, how| see(Some(s), p, how));
            }
            term_places(&b.term, &mut |p, how| see(None, p, how));
        }
        for (d, w) in defs.iter_mut().zip(writes) {
            *d = d.filter(|_| w == 1);
        }
        let mut reads = Reads {
            defs,
            uses,
            drop: i128::from(of.drop),
            only_dropped: false,
        };
        reads.only_dropped = func.blocks.iter().all(|b| match &b.term {
            Terminator::Call { callee, args, .. } => {
                let given = |a: &Operand| matches!(a, Operand::Copy(p) if ours(p.local));
                let drop = match callee {
                    Callee::Ptr(through) => reads.is_drop(&through.target, first),
                    _ => false,
                };
                drop || !args.iter().any(given)
            }
            _ => true,
        });
        reads
    }

    /// Is the read of the first field in statement `s` (`None`: in a terminator) the class's table?
    pub(super) fn known(&self, s: Option<&Stmt>) -> bool {
        self.only_dropped || s.is_some_and(|s| self.for_methods(s))
    }

    /// Is the table that `s` loads read for the entries of methods alone?
    fn for_methods(&self, s: &Stmt) -> bool {
        match s {
            Stmt::Assign(d, Rvalue::Use(_)) => self.uses_of(d).is_some_and(|uses| {
                (uses.iter())
                    .all(|(s, p)| p.proj.is_empty() && s.is_some_and(|s| self.is_methods_slot(s)))
            }),
            _ => self.is_methods_slot(s),
        }
    }

    /// Does `s` compute the address of a slot, not the drop's, that only its entry is read through?
    fn is_methods_slot(&self, s: &Stmt) -> bool {
        let Stmt::Assign(d, rv) = s else { return false };
        slot(rv).is_some_and(|(_, at)| at != self.drop)
            && (self.uses_of(d)).is_some_and(|uses| uses.iter().all(|(_, p)| p.proj[..] == ENTRY))
    }

    /// Where `d` is read, when it is a local with one definition.
    fn uses_of(&self, d: &Place) -> Option<&[(Option<&'f Stmt>, Place)]> {
        let l = d.local.0 as usize;
        (d.proj.is_empty() && self.defs[l].is_some()).then(|| &self.uses[l][..])
    }

    /// Is `f` the entry of the drop's slot in a table loaded from an object's first field?
    fn is_drop(&self, f: &Operand, first: &impl Fn(&Place) -> bool) -> bool {
        let def = |p: &Place| self.defs[p.local.0 as usize];
        let Operand::Copy(mut entry) = f.clone() else {
            return false;
        };
        if entry.proj.is_empty() {
            match def(&entry) {
                Some(Rvalue::Use(Operand::Copy(p))) => entry = p.clone(),
                _ => return false,
            }
        }
        let Some((table, at)) = def(&entry)
            .filter(|_| entry.proj[..] == ENTRY)
            .and_then(slot)
        else {
            return false;
        };
        let loaded = |p: &Place| {
            p.proj.is_empty() && matches!(def(p), Some(Rvalue::Use(Operand::Copy(p))) if first(p))
        };
        at == self.drop && (first(table) || loaded(table))
    }
}

/// The entry a slot's address leads to.
const ENTRY: [Proj; 1] = [Proj::Deref(Ty::Ptr)];

/// The slot whose address `rv` computes: where its table is, and its offset.
fn slot(rv: &Rvalue) -> Option<(&Place, i128)> {
    match rv {
        Rvalue::Binary(BinOp::PtrAdd, Operand::Copy(p), Operand::Const(Const::Int(at), _)) => {
            Some((p, at.get()))
        }
        _ => None,
    }
}
