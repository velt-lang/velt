//! A function's VIR as bytes (module docs of `cache`). The writer names what lies outside the
//! function by what it is: a called function or an extern by its symbol, an aggregate by its
//! structural spelling, a static by its link fingerprint (contents and relocation graph), a source
//! file by its path. Blocks and locals are the function's own and keep their numbers. Every enum
//! is matched without a catch-all arm, so a new VIR variant fails to compile until it is written.

use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{
    AggId, BasicBlock, BinOp, BlockId, Callee, Const, ExternId, FuncId, Function, Inline,
    Intrinsic, Linkage, LocalDecl, Operand, ParamAttrs, Place, Program, Proj, Rvalue, SrcLoc,
    StaticId, Stmt, Terminator, Ty, UnOp,
};

/// How the writer names the program's functions, externs, aggregates, statics and files.
pub(crate) struct Names<'p> {
    program: &'p Program,
    canon: Canon<'p>,
    /// Per aggregate, how many aggregates before it have the same spelling: a program can hold
    /// two layouts that are the same structure, and an aggregate is written as its spelling and
    /// this ordinal, so each keeps its own index.
    agg_ordinal: Vec<u32>,
}

impl<'p> Names<'p> {
    pub(crate) fn of(program: &'p Program) -> Names<'p> {
        let canon = Canon::new(program, Mode::Link);
        let agg_ordinal = agg_ordinals(&canon, program.aggs.len());
        Names {
            program,
            canon,
            agg_ordinal,
        }
    }
}

/// Per aggregate of a program of `count`, how many before it have its spelling.
pub(super) fn agg_ordinals(canon: &Canon, count: usize) -> Vec<u32> {
    let mut seen: rustc_hash::FxHashMap<&str, u32> = rustc_hash::FxHashMap::default();
    (0..count)
        .map(|i| {
            let n = seen.entry(canon.agg(AggId(i as u32))).or_insert(0);
            *n += 1;
            *n - 1
        })
        .collect()
}

/// `func` as bytes, or `None` for a function the cache doesn't hold: one that describes variables
/// for debuggers (`LocalDecl::debug`, builds with `-g`), or one that names something the
/// program doesn't have (an index out of range).
pub(crate) fn encode_function(names: &Names, func: &Function) -> Option<Vec<u8>> {
    let mut w = Writer {
        names,
        out: Vec::new(),
    };
    w.u128(super::version());
    w.function(func)?;
    Some(w.out)
}

struct Writer<'a, 'p> {
    names: &'a Names<'p>,
    out: Vec<u8>,
}

impl Writer<'_, '_> {
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }

    fn u64(&mut self, mut v: u64) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.out.push(byte);
                return;
            }
            self.out.push(byte | 0x80);
        }
    }

    fn u32(&mut self, v: u32) {
        self.u64(u64::from(v));
    }

    fn u128(&mut self, v: u128) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }

    fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    fn str(&mut self, s: &str) {
        self.u64(s.len() as u64);
        self.out.extend_from_slice(s.as_bytes());
    }

    fn func_ref(&mut self, id: FuncId) -> Option<()> {
        let symbol = &self.names.program.funcs.get(id.0 as usize)?.symbol;
        self.str(symbol);
        Some(())
    }

    fn extern_ref(&mut self, id: ExternId) -> Option<()> {
        let symbol = &self.names.program.externs.get(id.0 as usize)?.symbol;
        self.str(symbol);
        Some(())
    }

    fn agg_ref(&mut self, id: AggId) -> Option<()> {
        self.names.program.aggs.get(id.0 as usize)?;
        let spelling = self.names.canon.agg(id).to_string();
        self.str(&spelling);
        self.u32(self.names.agg_ordinal[id.0 as usize]);
        Some(())
    }

    fn static_ref(&mut self, id: StaticId) -> Option<()> {
        self.names.program.statics.get(id.0 as usize)?;
        self.u128(self.names.canon.static_fingerprint(id));
        Some(())
    }

    fn function(&mut self, f: &Function) -> Option<()> {
        // Every field, so a new one fails to compile here until it is written.
        let Function {
            symbol,
            params,
            ret,
            locals,
            blocks,
            linkage,
            locs,
            param_attrs,
            is_poll,
            target,
            baseline,
            cold,
            rare,
            inline,
            inline_calls,
            stops_unwind,
            c_abi,
        } = f;
        // A function C calls with structs by value (`@export`): the program's own code, not cached.
        if c_abi.is_some() {
            return None;
        }
        self.str(symbol);
        self.tys(params)?;
        self.ty(*ret)?;
        self.u64(locals.len() as u64);
        for l in locals {
            self.local_decl(l)?;
        }
        self.u64(blocks.len() as u64);
        for b in blocks {
            self.block(b)?;
        }
        self.linkage(*linkage);
        self.u64(locs.len() as u64);
        for block in locs {
            self.u64(block.len() as u64);
            for loc in block {
                self.opt_loc(*loc)?;
            }
        }
        self.u64(param_attrs.len() as u64);
        for a in param_attrs {
            self.param_attrs(a);
        }
        self.bool(*is_poll);
        let features: Vec<u32> = target.iter().map(|f| f.index()).collect();
        self.u64(features.len() as u64);
        for i in features {
            self.u32(i);
        }
        self.bool(*baseline);
        self.bool(*cold);
        self.bool(*rare);
        self.u8(match inline {
            Inline::Default => 0,
            Inline::Always => 1,
            Inline::Never => 2,
        });
        self.u64(inline_calls.len() as u64);
        for &c in inline_calls {
            self.func_ref(c)?;
        }
        self.bool(*stops_unwind);
        Some(())
    }

    fn local_decl(&mut self, l: &LocalDecl) -> Option<()> {
        let LocalDecl { ty, name, debug } = l;
        if debug.is_some() {
            return None;
        }
        self.ty(*ty)?;
        match name {
            None => self.u8(0),
            Some(n) => {
                self.u8(1);
                self.str(n);
            }
        }
        Some(())
    }

    fn linkage(&mut self, l: Linkage) {
        self.u8(match l {
            Linkage::Export => 0,
            Linkage::Internal => 1,
            Linkage::Import => 2,
        });
    }

    fn param_attrs(&mut self, a: &ParamAttrs) {
        let ParamAttrs {
            noalias,
            readonly,
            frozen,
            nonnull,
            dereferenceable,
        } = a;
        self.bool(*noalias);
        self.bool(*readonly);
        self.bool(*frozen);
        self.bool(*nonnull);
        self.u64(*dereferenceable);
    }

    fn opt_loc(&mut self, loc: Option<SrcLoc>) -> Option<()> {
        match loc {
            None => self.u8(0),
            Some(SrcLoc { file, line, col }) => {
                self.u8(1);
                let path = self.names.program.files.get(file as usize)?.clone();
                self.str(&path);
                self.u32(line);
                self.u32(col);
            }
        }
        Some(())
    }

    fn tys(&mut self, tys: &[Ty]) -> Option<()> {
        self.u64(tys.len() as u64);
        for &t in tys {
            self.ty(t)?;
        }
        Some(())
    }

    fn ty(&mut self, t: Ty) -> Option<()> {
        match t {
            Ty::I8 => self.u8(0),
            Ty::I16 => self.u8(1),
            Ty::I32 => self.u8(2),
            Ty::I64 => self.u8(3),
            Ty::U8 => self.u8(4),
            Ty::U16 => self.u8(5),
            Ty::U32 => self.u8(6),
            Ty::U64 => self.u8(7),
            Ty::F32 => self.u8(8),
            Ty::F64 => self.u8(9),
            Ty::Bool => self.u8(10),
            Ty::Ptr => self.u8(11),
            Ty::V128 => self.u8(12),
            Ty::Unit => self.u8(13),
            Ty::Agg(a) => {
                self.u8(14);
                self.agg_ref(a)?;
            }
        }
        Some(())
    }

    fn block(&mut self, b: &BasicBlock) -> Option<()> {
        let BasicBlock { stmts, term } = b;
        self.u64(stmts.len() as u64);
        for s in stmts {
            self.stmt(s)?;
        }
        self.term(term)
    }

    fn block_id(&mut self, b: BlockId) {
        self.u32(b.0);
    }

    fn stmt(&mut self, s: &Stmt) -> Option<()> {
        match s {
            Stmt::Assign(p, r) => {
                self.u8(0);
                self.place(p)?;
                self.rvalue(r)?;
            }
            Stmt::MemCopy { dst, src, size } => {
                self.u8(1);
                self.operand(dst)?;
                self.operand(src)?;
                self.u64(*size);
            }
            Stmt::MemCopyDyn {
                dst,
                src,
                len,
                overlapping,
            } => {
                self.u8(2);
                self.operand(dst)?;
                self.operand(src)?;
                self.operand(len)?;
                self.bool(*overlapping);
            }
            Stmt::MemSet { dst, byte, len } => {
                self.u8(3);
                self.operand(dst)?;
                self.operand(byte)?;
                self.operand(len)?;
            }
            Stmt::Nop => self.u8(4),
        }
        Some(())
    }

    fn term(&mut self, t: &Terminator) -> Option<()> {
        match t {
            Terminator::Goto(b) => {
                self.u8(0);
                self.block_id(*b);
            }
            Terminator::Branch { cond, then, els } => {
                self.u8(1);
                self.operand(cond)?;
                self.block_id(*then);
                self.block_id(*els);
            }
            Terminator::Switch {
                value,
                cases,
                default,
            } => {
                self.u8(2);
                self.operand(value)?;
                self.u64(cases.len() as u64);
                for &(v, b) in cases {
                    self.out.extend_from_slice(&v.to_le_bytes());
                    self.block_id(b);
                }
                self.block_id(*default);
            }
            Terminator::Return(o) => {
                self.u8(3);
                self.operand(o)?;
            }
            Terminator::Call {
                callee,
                args,
                dest,
                next,
                unwind,
            } => {
                self.u8(4);
                self.callee(callee)?;
                self.operands(args)?;
                match dest {
                    None => self.u8(0),
                    Some(p) => {
                        self.u8(1);
                        self.place(p)?;
                    }
                }
                self.block_id(*next);
                match unwind {
                    None => self.u8(0),
                    Some(b) => {
                        self.u8(1);
                        self.block_id(*b);
                    }
                }
            }
            Terminator::Unreachable => self.u8(5),
        }
        Some(())
    }

    fn callee(&mut self, c: &Callee) -> Option<()> {
        match c {
            Callee::Func(f) => {
                self.u8(0);
                self.func_ref(*f)?;
            }
            Callee::Extern(e) => {
                self.u8(1);
                self.extern_ref(*e)?;
            }
            Callee::Ptr {
                target,
                params,
                ret,
            } => {
                self.u8(2);
                self.operand(target)?;
                self.tys(params)?;
                self.ty(*ret)?;
            }
        }
        Some(())
    }

    fn place(&mut self, p: &Place) -> Option<()> {
        let Place { local, proj } = p;
        self.u32(local.0);
        self.u64(proj.len() as u64);
        for pr in proj {
            match pr {
                Proj::Field(i) => {
                    self.u8(0);
                    self.u32(*i);
                }
                Proj::Deref(t) => {
                    self.u8(1);
                    self.ty(*t)?;
                }
                Proj::Cast(a) => {
                    self.u8(2);
                    self.agg_ref(*a)?;
                }
            }
        }
        Some(())
    }

    fn operands(&mut self, ops: &[Operand]) -> Option<()> {
        self.u64(ops.len() as u64);
        for o in ops {
            self.operand(o)?;
        }
        Some(())
    }

    fn operand(&mut self, o: &Operand) -> Option<()> {
        match o {
            Operand::Copy(p) => {
                self.u8(0);
                self.place(p)?;
            }
            Operand::Const(c, t) => {
                self.u8(1);
                self.constant(c)?;
                self.ty(*t)?;
            }
        }
        Some(())
    }

    fn constant(&mut self, c: &Const) -> Option<()> {
        match c {
            Const::Int(v) => {
                self.u8(0);
                self.out.extend_from_slice(&v.to_le_bytes());
            }
            Const::Float(v) => {
                self.u8(1);
                self.out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
            Const::Bool(v) => {
                self.u8(2);
                self.bool(*v);
            }
            Const::Unit => self.u8(3),
            Const::Static(s) => {
                self.u8(4);
                self.static_ref(*s)?;
            }
            Const::Func(f) => {
                self.u8(5);
                self.func_ref(*f)?;
            }
            Const::Extern(e) => {
                self.u8(6);
                self.extern_ref(*e)?;
            }
        }
        Some(())
    }

    fn rvalue(&mut self, r: &Rvalue) -> Option<()> {
        match r {
            Rvalue::Use(o) => {
                self.u8(0);
                self.operand(o)?;
            }
            Rvalue::Unary(op, o) => {
                self.u8(1);
                self.u8(unop(*op));
                self.operand(o)?;
            }
            Rvalue::Binary(op, a, b) => {
                self.u8(2);
                self.u8(binop(*op));
                self.operand(a)?;
                self.operand(b)?;
            }
            Rvalue::Cast(o, t) => {
                self.u8(3);
                self.operand(o)?;
                self.ty(*t)?;
            }
            Rvalue::AddrOf(p) => {
                self.u8(4);
                self.place(p)?;
            }
            Rvalue::Aggregate(a, ops) => {
                self.u8(5);
                self.agg_ref(*a)?;
                self.operands(ops)?;
            }
            Rvalue::Intrinsic(i, ops) => {
                self.u8(6);
                match i {
                    Intrinsic::Math(op) => {
                        self.u8(0);
                        let index = velt_vir::math::MathOp::ALL.iter().position(|m| m == op)?;
                        self.u64(index as u64);
                    }
                    Intrinsic::TruncI64 { f32 } => {
                        self.u8(1);
                        self.bool(*f32);
                    }
                }
                self.operands(ops)?;
            }
        }
        Some(())
    }
}

pub(super) fn unop(op: UnOp) -> u8 {
    match op {
        UnOp::Neg => 0,
        UnOp::Not => 1,
        UnOp::BitNot => 2,
    }
}

pub(super) fn binop(op: BinOp) -> u8 {
    match op {
        BinOp::Add => 0,
        BinOp::Sub => 1,
        BinOp::Mul => 2,
        BinOp::Div => 3,
        BinOp::Rem => 4,
        BinOp::BitAnd => 5,
        BinOp::BitOr => 6,
        BinOp::BitXor => 7,
        BinOp::Shl => 8,
        BinOp::Shr => 9,
        BinOp::UShr => 10,
        BinOp::Eq => 11,
        BinOp::Ne => 12,
        BinOp::Lt => 13,
        BinOp::Le => 14,
        BinOp::Gt => 15,
        BinOp::Ge => 16,
        BinOp::PtrAdd => 17,
    }
}
