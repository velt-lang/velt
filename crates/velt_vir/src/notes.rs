//! What a function refers to ([`FnNotes`]): for the steps that follow functions through a whole
//! program (which the start reaches, which nothing calls), so that they need no function's blocks.

use std::borrow::Cow;

use crate::vir::{Callee, Const, ExternId, FuncId, Function, Operand, Rvalue};
use crate::vir::{StaticId, Stmt, Terminator};

/// What a function refers to, each list sorted and without repeats. The numbers are those of its
/// program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FnNotes {
    /// The functions it calls directly.
    pub calls: Vec<FuncId>,
    /// The functions whose address it takes.
    pub addresses: Vec<FuncId>,
    /// The externs it calls.
    pub extern_calls: Vec<ExternId>,
    /// The externs whose address it takes.
    pub extern_addresses: Vec<ExternId>,
    /// The statics it uses.
    pub statics: Vec<StaticId>,
    /// Whether some block of it returns. False for one without blocks, which may.
    pub returns: bool,
}

impl FnNotes {
    pub fn of(func: &Function) -> FnNotes {
        let mut notes = FnNotes::default();
        each_const(func, &mut |c| match c {
            Const::Func(f) => notes.addresses.push(*f),
            Const::Extern(e) => notes.extern_addresses.push(*e),
            Const::Static(s) => notes.statics.push(*s),
            _ => {}
        });
        for b in &func.blocks {
            match &b.term {
                Terminator::Call {
                    callee: Callee::Func(f),
                    ..
                } => notes.calls.push(*f),
                Terminator::Call {
                    callee: Callee::Extern(e),
                    ..
                } => notes.extern_calls.push(*e),
                Terminator::Return(_) => notes.returns = true,
                _ => {}
            }
        }
        sort(&mut notes.calls);
        sort(&mut notes.addresses);
        sort(&mut notes.extern_calls);
        sort(&mut notes.extern_addresses);
        sort(&mut notes.statics);
        notes
    }

    /// The functions it calls directly or takes the address of (one it does both to, twice).
    pub fn functions(&self) -> impl Iterator<Item = FuncId> + '_ {
        self.calls.iter().chain(&self.addresses).copied()
    }

    /// Everything it refers to, as constants.
    pub fn constants(&self) -> impl Iterator<Item = Const> + '_ {
        let externs = self.extern_calls.iter().chain(&self.extern_addresses);
        (self.functions().map(Const::Func))
            .chain(externs.copied().map(Const::Extern))
            .chain(self.statics.iter().copied().map(Const::Static))
    }
}

fn sort<T: Ord + Copy>(list: &mut Vec<T>) {
    list.sort_unstable();
    list.dedup();
    list.shrink_to_fit();
}

/// Where a step finds the notes of a program's functions, by number: made as it asks for them, or
/// kept from when the function had its blocks.
pub trait Noted {
    fn notes(&self, func: FuncId) -> Cow<'_, FnNotes>;
}

impl Noted for [Function] {
    fn notes(&self, func: FuncId) -> Cow<'_, FnNotes> {
        let f = &self[func.0 as usize];
        match f.packed.refers() {
            Some(notes) => Cow::Borrowed(notes),
            None => Cow::Owned(FnNotes::of(&f.whole())),
        }
    }
}

impl Noted for [FnNotes] {
    fn notes(&self, func: FuncId) -> Cow<'_, FnNotes> {
        Cow::Borrowed(&self[func.0 as usize])
    }
}

/// Every constant among the operands of `func`, a call through a pointer's target included; not the
/// callee of a direct call.
pub fn each_const(func: &Function, each: &mut dyn FnMut(&Const)) {
    let mut op = |o: &Operand| {
        if let Operand::Const(c, _) = o {
            each(c);
        }
    };
    for b in &func.blocks {
        for s in &b.stmts {
            match s {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => op(a),
                    Rvalue::Binary(_, a, c) => {
                        op(a);
                        op(c);
                    }
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        ops.iter().for_each(&mut op)
                    }
                    Rvalue::AddrOf(_) => {}
                },
                Stmt::MemCopy { dst, src, .. } => [dst, src].into_iter().for_each(&mut op),
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    [dst, src, len].into_iter().for_each(&mut op)
                }
                Stmt::MemSet { dst, byte, len } => [dst, byte, len].into_iter().for_each(&mut op),
                Stmt::Nop => {}
            }
        }
        match &b.term {
            Terminator::Branch { cond: o, .. }
            | Terminator::Switch { value: o, .. }
            | Terminator::Return(o) => op(o),
            Terminator::Call { callee, args, .. } => {
                if let Callee::Ptr(through) = callee {
                    op(&through.target);
                }
                args.iter().for_each(&mut op);
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::{BasicBlock, BlockId, Linkage, Local, Place, PtrCallee, Ty};

    /// Each way of referring to something is noted, once, and the two ways of a function and of an
    /// extern apart.
    #[test]
    fn notes_what_every_kind_of_block_refers_to() {
        let c = |c: Const| Operand::Const(c, Ty::Ptr);
        let func = |n| c(Const::Func(FuncId(n)));
        let to = |s| Place::local(Local(s));
        let call = |callee, args, next| Terminator::Call {
            callee,
            args,
            dest: None,
            next: BlockId(next),
            unwind: None,
        };
        let block = |stmts, term| BasicBlock { stmts, term };
        let through = PtrCallee {
            target: func(6),
            params: vec![],
            ret: Ty::Unit,
        };
        let mut f = Function::new("f".into(), vec![], Ty::Ptr, Linkage::Internal);
        f.blocks = vec![
            block(
                vec![
                    Stmt::Assign(to(0), Rvalue::Use(func(4))),
                    Stmt::Assign(to(0), Rvalue::Use(func(4))),
                    Stmt::MemCopy {
                        dst: Operand::Copy(to(0)),
                        src: c(Const::Static(StaticId(7))),
                        size: 8,
                    },
                ],
                call(Callee::Func(FuncId(9)), vec![func(5)], 1),
            ),
            block(vec![], call(Callee::Func(FuncId(4)), vec![], 2)),
            block(vec![], call(Callee::Ptr(Box::new(through)), vec![], 3)),
            block(
                vec![],
                call(
                    Callee::Extern(ExternId(1)),
                    vec![c(Const::Extern(ExternId(2)))],
                    4,
                ),
            ),
            block(vec![], Terminator::Unreachable),
        ];
        let mut want = FnNotes {
            calls: vec![FuncId(4), FuncId(9)],
            addresses: vec![FuncId(4), FuncId(5), FuncId(6)],
            extern_calls: vec![ExternId(1)],
            extern_addresses: vec![ExternId(2)],
            statics: vec![StaticId(7)],
            returns: false,
        };
        assert_eq!(FnNotes::of(&f), want);
        f.blocks[4].term = Terminator::Return(c(Const::Static(StaticId(3))));
        (want.statics, want.returns) = (vec![StaticId(3), StaticId(7)], true);
        assert_eq!(FnNotes::of(&f), want);
    }
}
