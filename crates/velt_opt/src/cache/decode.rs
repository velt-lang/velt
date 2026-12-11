//! Bytes of `codec` back into a function of this program: names resolve to this program's
//! indices; one that doesn't resolve (a symbol the program lacks, two statics with the same
//! contents) makes the entry unusable here, `None`.

use rustc_hash::FxHashMap;
use velt_vir::fingerprint::{Canon, Fingerprint, Mode};
use velt_vir::vir::{
    AggId, BasicBlock, BinOp, BlockId, Callee, Const, ExternId, FuncId, Function, Inline,
    Intrinsic, Linkage, Local, LocalDecl, Operand, ParamAttrs, Place, Program, Proj, Rvalue,
    SrcLoc, StaticId, Stmt, Terminator, Ty, UnOp,
};

use super::codec::{binop, unop};

/// Where this program's functions, externs, aggregates, statics and files are, by the names the
/// codec writes.
pub(crate) struct Resolve {
    funcs: FxHashMap<String, FuncId>,
    externs: FxHashMap<String, ExternId>,
    /// By spelling and ordinal among the aggregates with that spelling (`codec::agg_ordinals`).
    aggs: FxHashMap<(String, u32), AggId>,
    /// `None`: two statics with these contents, so a reference can't tell them apart.
    statics: FxHashMap<Fingerprint, Option<StaticId>>,
    files: FxHashMap<String, u32>,
}

impl Resolve {
    pub(crate) fn of(program: &Program) -> Resolve {
        let canon = Canon::new(program, Mode::Link);
        let mut statics: FxHashMap<Fingerprint, Option<StaticId>> = FxHashMap::default();
        for i in 0..program.statics.len() {
            let id = StaticId(i as u32);
            statics
                .entry(canon.static_fingerprint(id))
                .and_modify(|s| *s = None)
                .or_insert(Some(id));
        }
        Resolve {
            funcs: (program.funcs.iter().enumerate())
                .map(|(i, f)| (f.symbol.clone(), FuncId(i as u32)))
                .collect(),
            externs: (program.externs.iter().enumerate())
                .map(|(i, e)| (e.symbol.clone(), ExternId(i as u32)))
                .collect(),
            aggs: (super::codec::agg_ordinals(&canon, program.aggs.len()).into_iter())
                .enumerate()
                .map(|(i, n)| ((canon.agg(AggId(i as u32)).to_string(), n), AggId(i as u32)))
                .collect(),
            statics,
            files: (program.files.iter().enumerate())
                .map(|(i, f)| (f.clone(), i as u32))
                .collect(),
        }
    }
}

/// The function `bytes` hold, with this program's indices; `None` when they were written by
/// another codec version, are cut short, or name something this program can't resolve.
pub(crate) fn decode_function(resolve: &Resolve, bytes: &[u8]) -> Option<Function> {
    let mut r = Reader {
        resolve,
        bytes,
        at: 0,
    };
    if r.u128()? != super::version() {
        return None;
    }
    let f = r.function()?;
    (r.at == bytes.len()).then_some(f)
}

/// The unary operators in the codec's numbering (`codec::unop`).
const UNOPS: [UnOp; 3] = [UnOp::Neg, UnOp::Not, UnOp::BitNot];

/// The binary operators in the codec's numbering (`codec::binop`).
const BINOPS: [BinOp; 18] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::Mul,
    BinOp::Div,
    BinOp::Rem,
    BinOp::BitAnd,
    BinOp::BitOr,
    BinOp::BitXor,
    BinOp::Shl,
    BinOp::Shr,
    BinOp::UShr,
    BinOp::Eq,
    BinOp::Ne,
    BinOp::Lt,
    BinOp::Le,
    BinOp::Gt,
    BinOp::Ge,
    BinOp::PtrAdd,
];

struct Reader<'a> {
    resolve: &'a Resolve,
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    fn u64(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            v |= u64::from(b & 0x7f).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn u32(&mut self) -> Option<u32> {
        u32::try_from(self.u64()?).ok()
    }

    /// A length, bounded by the bytes left (each item takes at least one byte).
    fn len(&mut self) -> Option<usize> {
        let n = usize::try_from(self.u64()?).ok()?;
        (n <= self.bytes.len() - self.at).then_some(n)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let slice = self.bytes.get(self.at..self.at + N)?;
        self.at += N;
        slice.try_into().ok()
    }

    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.array()?))
    }

    fn i128(&mut self) -> Option<i128> {
        Some(i128::from_le_bytes(self.array()?))
    }

    fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn str(&mut self) -> Option<String> {
        let n = self.len()?;
        let s = std::str::from_utf8(self.bytes.get(self.at..self.at + n)?).ok()?;
        self.at += n;
        Some(s.to_string())
    }

    fn func_ref(&mut self) -> Option<FuncId> {
        let s = self.str()?;
        self.resolve.funcs.get(&s).copied()
    }

    fn extern_ref(&mut self) -> Option<ExternId> {
        let s = self.str()?;
        self.resolve.externs.get(&s).copied()
    }

    fn agg_ref(&mut self) -> Option<AggId> {
        let s = self.str()?;
        let n = self.u32()?;
        self.resolve.aggs.get(&(s, n)).copied()
    }

    fn static_ref(&mut self) -> Option<StaticId> {
        let fp = self.u128()?;
        self.resolve.statics.get(&fp).copied().flatten()
    }

    fn function(&mut self) -> Option<Function> {
        let symbol = self.str()?;
        let params = self.tys()?;
        let ret = self.ty()?;
        let locals = (0..self.len()?)
            .map(|_| self.local_decl())
            .collect::<Option<Vec<_>>>()?;
        let blocks = (0..self.len()?)
            .map(|_| self.block())
            .collect::<Option<Vec<_>>>()?;
        let linkage = match self.u8()? {
            0 => Linkage::Export,
            1 => Linkage::Internal,
            2 => Linkage::Import,
            _ => return None,
        };
        let locs = (0..self.len()?)
            .map(|_| {
                (0..self.len()?)
                    .map(|_| self.opt_loc())
                    .collect::<Option<Vec<_>>>()
            })
            .collect::<Option<Vec<_>>>()?;
        let param_attrs = (0..self.len()?)
            .map(|_| self.param_attrs())
            .collect::<Option<Vec<_>>>()?;
        let is_poll = self.bool()?;
        let mut target = velt_vir::simd::ExtSet::NONE;
        for _ in 0..self.len()? {
            let i = self.u32()? as usize;
            target = target.with(*velt_common::cpu_features::CpuFeature::ALL.get(i)?);
        }
        let baseline = self.bool()?;
        let cold = self.bool()?;
        let rare = self.bool()?;
        let inline = match self.u8()? {
            0 => Inline::Default,
            1 => Inline::Always,
            2 => Inline::Never,
            _ => return None,
        };
        let inline_calls = (0..self.len()?)
            .map(|_| self.func_ref())
            .collect::<Option<Vec<_>>>()?;
        let stops_unwind = self.bool()?;
        Some(Function {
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
            c_abi: None,
        })
    }

    fn local_decl(&mut self) -> Option<LocalDecl> {
        let ty = self.ty()?;
        let name = match self.u8()? {
            0 => None,
            1 => Some(self.str()?),
            _ => return None,
        };
        Some(LocalDecl {
            ty,
            name,
            debug: None,
        })
    }

    fn param_attrs(&mut self) -> Option<ParamAttrs> {
        Some(ParamAttrs {
            noalias: self.bool()?,
            readonly: self.bool()?,
            frozen: self.bool()?,
            nonnull: self.bool()?,
            dereferenceable: self.u64()?,
        })
    }

    fn opt_loc(&mut self) -> Option<Option<SrcLoc>> {
        match self.u8()? {
            0 => Some(None),
            1 => {
                let path = self.str()?;
                let file = *self.resolve.files.get(&path)?;
                Some(Some(SrcLoc {
                    file,
                    line: self.u32()?,
                    col: self.u32()?,
                }))
            }
            _ => None,
        }
    }

    fn tys(&mut self) -> Option<Vec<Ty>> {
        (0..self.len()?).map(|_| self.ty()).collect()
    }

    fn ty(&mut self) -> Option<Ty> {
        Some(match self.u8()? {
            0 => Ty::I8,
            1 => Ty::I16,
            2 => Ty::I32,
            3 => Ty::I64,
            4 => Ty::U8,
            5 => Ty::U16,
            6 => Ty::U32,
            7 => Ty::U64,
            8 => Ty::F32,
            9 => Ty::F64,
            10 => Ty::Bool,
            11 => Ty::Ptr,
            12 => Ty::V128,
            13 => Ty::Unit,
            14 => Ty::Agg(self.agg_ref()?),
            _ => return None,
        })
    }

    fn block(&mut self) -> Option<BasicBlock> {
        let stmts = (0..self.len()?)
            .map(|_| self.stmt())
            .collect::<Option<Vec<_>>>()?;
        let term = self.term()?;
        Some(BasicBlock { stmts, term })
    }

    fn block_id(&mut self) -> Option<BlockId> {
        Some(BlockId(self.u32()?))
    }

    fn opt_block(&mut self) -> Option<Option<BlockId>> {
        match self.u8()? {
            0 => Some(None),
            1 => Some(Some(self.block_id()?)),
            _ => None,
        }
    }

    fn stmt(&mut self) -> Option<Stmt> {
        Some(match self.u8()? {
            0 => Stmt::Assign(self.place()?, self.rvalue()?),
            1 => Stmt::MemCopy {
                dst: self.operand()?,
                src: self.operand()?,
                size: self.u64()?,
            },
            2 => Stmt::MemCopyDyn {
                dst: self.operand()?,
                src: self.operand()?,
                len: self.operand()?,
                overlapping: self.bool()?,
            },
            3 => Stmt::MemSet {
                dst: self.operand()?,
                byte: self.operand()?,
                len: self.operand()?,
            },
            4 => Stmt::Nop,
            _ => return None,
        })
    }

    fn term(&mut self) -> Option<Terminator> {
        Some(match self.u8()? {
            0 => Terminator::Goto(self.block_id()?),
            1 => Terminator::Branch {
                cond: self.operand()?,
                then: self.block_id()?,
                els: self.block_id()?,
            },
            2 => {
                let value = self.operand()?;
                let cases = (0..self.len()?)
                    .map(|_| Some((self.i128()?, self.block_id()?)))
                    .collect::<Option<Vec<_>>>()?;
                Terminator::Switch {
                    value,
                    cases,
                    default: self.block_id()?,
                }
            }
            3 => Terminator::Return(self.operand()?),
            4 => {
                let callee = self.callee()?;
                let args = self.operands()?;
                let dest = match self.u8()? {
                    0 => None,
                    1 => Some(self.place()?),
                    _ => return None,
                };
                Terminator::Call {
                    callee,
                    args,
                    dest,
                    next: self.block_id()?,
                    unwind: self.opt_block()?,
                }
            }
            5 => Terminator::Unreachable,
            _ => return None,
        })
    }

    fn callee(&mut self) -> Option<Callee> {
        Some(match self.u8()? {
            0 => Callee::Func(self.func_ref()?),
            1 => Callee::Extern(self.extern_ref()?),
            2 => Callee::Ptr {
                target: self.operand()?,
                params: self.tys()?,
                ret: self.ty()?,
            },
            _ => return None,
        })
    }

    fn place(&mut self) -> Option<Place> {
        let local = Local(self.u32()?);
        let proj = (0..self.len()?)
            .map(|_| {
                Some(match self.u8()? {
                    0 => Proj::Field(self.u32()?),
                    1 => Proj::Deref(self.ty()?),
                    2 => Proj::Cast(self.agg_ref()?),
                    _ => return None,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Place { local, proj })
    }

    fn operands(&mut self) -> Option<Vec<Operand>> {
        (0..self.len()?).map(|_| self.operand()).collect()
    }

    fn operand(&mut self) -> Option<Operand> {
        Some(match self.u8()? {
            0 => Operand::Copy(self.place()?),
            1 => Operand::Const(self.constant()?, self.ty()?),
            _ => return None,
        })
    }

    fn constant(&mut self) -> Option<Const> {
        Some(match self.u8()? {
            0 => Const::Int(self.i128()?),
            1 => Const::Float(f64::from_bits(u64::from_le_bytes(self.array()?))),
            2 => Const::Bool(self.bool()?),
            3 => Const::Unit,
            4 => Const::Static(self.static_ref()?),
            5 => Const::Func(self.func_ref()?),
            6 => Const::Extern(self.extern_ref()?),
            _ => return None,
        })
    }

    fn rvalue(&mut self) -> Option<Rvalue> {
        Some(match self.u8()? {
            0 => Rvalue::Use(self.operand()?),
            1 => {
                let op = *UNOPS.get(self.u8()? as usize)?;
                debug_assert_eq!(unop(op) as usize, UNOPS.iter().position(|o| *o == op)?);
                Rvalue::Unary(op, self.operand()?)
            }
            2 => {
                let op = *BINOPS.get(self.u8()? as usize)?;
                debug_assert_eq!(binop(op) as usize, BINOPS.iter().position(|o| *o == op)?);
                Rvalue::Binary(op, self.operand()?, self.operand()?)
            }
            3 => Rvalue::Cast(self.operand()?, self.ty()?),
            4 => Rvalue::AddrOf(self.place()?),
            5 => Rvalue::Aggregate(self.agg_ref()?, self.operands()?),
            6 => {
                let i = match self.u8()? {
                    0 => {
                        let index = usize::try_from(self.u64()?).ok()?;
                        Intrinsic::Math(*velt_vir::math::MathOp::ALL.get(index)?)
                    }
                    1 => Intrinsic::TruncI64 { f32: self.bool()? },
                    _ => return None,
                };
                Rvalue::Intrinsic(i, self.operands()?)
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
pub(super) fn operator_tables() -> (&'static [UnOp], &'static [BinOp]) {
    (&UNOPS, &BINOPS)
}
