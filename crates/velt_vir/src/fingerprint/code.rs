//! A function's lowered code as bytes, for a key ([`code_bytes`]): what [`super::Canon::text`] in
//! link mode says of it, at a fraction of its cost. What the code refers to isn't in them, only
//! where it does: whoever keys by them adds what each reference is (velt_codegen_cl `kept::Refs`).
//!
//! Every type is taken apart with all its fields named, so that a new one doesn't compile until
//! it is written here or left out on purpose. Each thing starts with what it is and lists with
//! their length, so no two functions give the same bytes.

use crate::vir::{
    AggId, BasicBlock, Callee, Const, Function, Intrinsic, Operand, Place, Proj, PtrCallee, Rvalue,
    Stmt, Terminator, Ty,
};

/// `func`'s signature, the types of its locals and its blocks, added to `out`. `agg` names an
/// aggregate by what it is.
pub fn code_bytes(func: &Function, agg: &dyn Fn(AggId) -> u128, out: &mut Vec<u8>) {
    let mut w = Writer { agg, out };
    w.len(func.params.len());
    func.params.iter().for_each(|&t| w.ty(t));
    w.ty(func.ret);
    w.len(func.locals.len());
    func.locals.iter().for_each(|l| w.ty(l.ty));
    w.len(func.blocks.len());
    for BasicBlock { stmts, term } in &func.blocks {
        w.len(stmts.len());
        stmts.iter().for_each(|s| w.stmt(s));
        w.term(term);
    }
}

struct Writer<'a> {
    agg: &'a dyn Fn(AggId) -> u128,
    out: &'a mut Vec<u8>,
}

impl Writer<'_> {
    fn byte(&mut self, b: u8) {
        self.out.push(b);
    }

    /// LEB128.
    fn number(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.byte(n as u8 | 0x80);
            n >>= 7;
        }
        self.byte(n as u8);
    }

    fn len(&mut self, n: usize) {
        self.number(n as u64);
    }

    /// An aggregate comes after every other type.
    fn ty(&mut self, ty: Ty) {
        let kind = match ty {
            Ty::I8 => 0,
            Ty::I16 => 1,
            Ty::I32 => 2,
            Ty::I64 => 3,
            Ty::U8 => 4,
            Ty::U16 => 5,
            Ty::U32 => 6,
            Ty::U64 => 7,
            Ty::F32 => 8,
            Ty::F64 => 9,
            Ty::Bool => 10,
            Ty::Ptr => 11,
            Ty::V128 => 12,
            Ty::Unit => 13,
            Ty::Agg(id) => {
                self.byte(14);
                return self.agg(id);
            }
        };
        self.byte(kind);
    }

    fn agg(&mut self, id: AggId) {
        let what = (self.agg)(id);
        self.out.extend_from_slice(&what.to_le_bytes());
    }

    fn place(&mut self, place: &Place) {
        let Place { local, proj } = place;
        self.number(local.0.into());
        self.len(proj.len());
        for p in proj {
            match p {
                Proj::Field(n) => {
                    self.byte(0);
                    self.number((*n).into());
                }
                Proj::Deref(ty) => {
                    self.byte(1);
                    self.ty(*ty);
                }
                Proj::Cast(id) => {
                    self.byte(2);
                    self.agg(*id);
                }
            }
        }
    }

    fn constant(&mut self, c: &Const) {
        match c {
            Const::Int(v) => {
                // Most are small: their sign in the lowest bit.
                let v = v.get();
                let folded = ((v << 1) ^ (v >> 127)) as u128;
                match u64::try_from(folded) {
                    Ok(small) => {
                        self.byte(1);
                        self.number(small);
                    }
                    Err(_) => {
                        self.byte(9);
                        self.out.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
            Const::Float(v) => {
                self.byte(2);
                self.out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Const::Bool(b) => self.byte(3 + u8::from(*b)),
            Const::Unit => self.byte(5),
            Const::Static(_) => self.byte(6),
            Const::Func(_) => self.byte(7),
            Const::Extern(_) => self.byte(8),
        }
    }

    fn operand(&mut self, op: &Operand) {
        match op {
            Operand::Copy(place) => {
                self.byte(0);
                self.place(place);
            }
            Operand::Const(c, ty) => {
                self.constant(c);
                self.ty(*ty);
            }
        }
    }

    fn operands(&mut self, ops: &[Operand]) {
        self.len(ops.len());
        ops.iter().for_each(|op| self.operand(op));
    }

    fn rvalue(&mut self, rv: &Rvalue) {
        match rv {
            Rvalue::Use(a) => {
                self.byte(0);
                self.operand(a);
            }
            Rvalue::Unary(op, a) => {
                self.byte(1);
                self.byte(*op as u8);
                self.operand(a);
            }
            Rvalue::Binary(op, a, b) => {
                self.byte(2);
                self.byte(*op as u8);
                self.operand(a);
                self.operand(b);
            }
            Rvalue::Cast(a, ty) => {
                self.byte(3);
                self.operand(a);
                self.ty(*ty);
            }
            Rvalue::AddrOf(place) => {
                self.byte(4);
                self.place(place);
            }
            Rvalue::Aggregate(id, ops) => {
                self.byte(5);
                self.agg(*id);
                self.operands(ops);
            }
            Rvalue::Intrinsic(i, ops) => {
                self.byte(6);
                match i {
                    Intrinsic::Math(op) => {
                        self.byte(0);
                        self.byte(*op as u8);
                    }
                    Intrinsic::TruncI64 { f32 } => self.byte(1 + u8::from(*f32)),
                }
                self.operands(ops);
            }
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Assign(place, rv) => {
                self.byte(0);
                self.place(place);
                self.rvalue(rv);
            }
            Stmt::MemCopy { dst, src, size } => {
                self.byte(1);
                self.number(*size);
                self.operand(dst);
                self.operand(src);
            }
            Stmt::MemCopyDyn {
                dst,
                src,
                len,
                overlapping,
            } => {
                self.byte(2 + u8::from(*overlapping));
                [dst, src, len].iter().for_each(|op| self.operand(op));
            }
            Stmt::MemSet { dst, byte, len } => {
                self.byte(4);
                [dst, byte, len].iter().for_each(|op| self.operand(op));
            }
            Stmt::Nop => self.byte(5),
        }
    }

    fn term(&mut self, term: &Terminator) {
        match term {
            Terminator::Goto(b) => {
                self.byte(0);
                self.number(b.0.into());
            }
            Terminator::Branch { cond, then, els } => {
                self.byte(1);
                self.operand(cond);
                self.number(then.0.into());
                self.number(els.0.into());
            }
            Terminator::Switch {
                value,
                cases,
                default,
            } => {
                self.byte(2);
                self.operand(value);
                self.len(cases.len());
                for (case, b) in cases {
                    self.out.extend_from_slice(&case.to_le_bytes());
                    self.number(b.0.into());
                }
                self.number(default.0.into());
            }
            Terminator::Return(op) => {
                self.byte(3);
                self.operand(op);
            }
            Terminator::Call {
                callee,
                args,
                dest,
                next,
                unwind,
            } => {
                self.byte(4);
                self.callee(callee);
                self.operands(args);
                self.byte(u8::from(dest.is_some()));
                if let Some(dest) = dest {
                    self.place(dest);
                }
                self.number(next.0.into());
                self.number(unwind.map_or(0, |b| u64::from(b.0) + 1));
            }
            Terminator::Unreachable => self.byte(5),
        }
    }

    fn callee(&mut self, callee: &Callee) {
        match callee {
            Callee::Func(_) => self.byte(0),
            Callee::Extern(_) => self.byte(1),
            Callee::Ptr(through) => {
                let PtrCallee {
                    target,
                    params,
                    ret,
                } = &**through;
                self.byte(2);
                self.operand(target);
                self.len(params.len());
                params.iter().for_each(|&t| self.ty(t));
                self.ty(*ret);
            }
        }
    }
}
