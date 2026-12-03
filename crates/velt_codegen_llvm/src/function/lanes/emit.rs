//! Emitting a run (`super::Run`) as vector instructions, and the slot allocas.
//!
//! A vector of a lane count that is not a power of two is a few power-of-two chunks, largest
//! first, in registers as in memory ([`chunks`]): a `Vec3` is a `<2 x double>` and a `double`.
//! No chunk is wider than a vector register (`Target::vector_bytes`): an `F64x8` is four
//! `<2 x double>` on arm64 and x86-64 without AVX, where one `<8 x double>` made LLVM copy
//! register groups around (x86-64's 16 xmm registers ran out).
//! Each chunk is one whole register on arm64 and x86-64, and a lone last lane is a plain
//! scalar, which a callee-saved register keeps across a call (only the low 64 bits of arm64's
//! vector registers are callee-saved). As one `<3 x double>` or a padded `<4 x double>`, LLVM
//! would spill both halves around calls and move lanes between registers where the halves
//! meet. A slot is an array alloca accessed chunk by chunk, so LLVM's scalar replacement makes
//! each chunk one value.
//!
//! A struct local's own memory (no pointer on the way) is read and written lane by lane, the
//! chunks put together and taken apart in registers. Its alloca is what a call writes: once LLVM
//! inlines the call, the callee's stores are scalar, and a chunk loaded where a lane was stored
//! makes LLVM's scalar replacement promote that alloca as a vector, a load, an insert and a store
//! per lane store, which it does in time proportional to the block for each such alloca:
//! quadratic in a function into which thousands of calls are inlined (`first`). Scalar accesses
//! give it one value per lane, and the vector instructions stay.

use velt_vir::math::MathOp;
use velt_vir::vir::{BinOp, Operand, Place, Ty};

use super::places::behind_pointer;
use super::{LaneOp, Run, Vector};
use crate::function::{Emitter, Val};
use crate::tbaa::Access;
use crate::types::scalar_type;
use crate::CodegenResult;

/// The chunks of `width` lanes: power-of-two lane counts of at most `max` (a power of two),
/// largest first, as (first lane, lane count).
pub(super) fn chunks(width: usize, max: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut lane = 0;
    while lane < width {
        let k = (1 << (usize::BITS - 1 - (width - lane).leading_zeros())).min(max);
        out.push((lane, k));
        lane += k;
    }
    out
}

/// The LLVM type of a chunk of `k` lanes of `t`.
fn chunk_type(k: usize, t: &str) -> String {
    match k {
        1 => t.to_string(),
        _ => format!("<{k} x {t}>"),
    }
}

impl Emitter<'_> {
    /// The chunks of `run`'s lanes, each at most a vector register.
    fn chunks(&self, run: &Run) -> Vec<(usize, usize)> {
        let lane = run.ty.scalar_size().unwrap_or(8);
        chunks(run.width, (self.vector_bytes / lane).max(1) as usize)
    }

    /// The allocas of the slots (entry block).
    pub(in crate::function) fn slot_allocas(&mut self) {
        for (s, &(ty, n)) in self.slots.list.clone().iter().enumerate() {
            let align = ty.scalar_size().unwrap_or(8);
            let t = scalar_type(ty);
            self.line(format!("%s{s} = alloca [{n} x {t}], align {align}"));
        }
    }

    /// All lanes of `run` at once, chunk by chunk: operands, the operation, the result's store.
    pub(in crate::function) fn lane_run(&mut self, run: &Run) -> CodegenResult<()> {
        let t = scalar_type(run.ty);
        let parts = self.chunks(run);
        let mut vals = Vec::with_capacity(run.args.len());
        for a in &run.args {
            vals.push(self.vector_value(a, run)?);
        }
        let mut out = Vec::with_capacity(parts.len());
        for (c, &(_, k)) in parts.iter().enumerate() {
            let ct = chunk_type(k, t);
            let v = match (run.op, &vals[..]) {
                (LaneOp::Copy, [a]) => a[c].clone(),
                (LaneOp::Neg, [a]) => self.inst(format!("fneg {ct} {}", a[c])),
                (LaneOp::Bin(op), [a, b]) => {
                    let instr = match op {
                        BinOp::Add => "fadd",
                        BinOp::Sub => "fsub",
                        BinOp::Mul => "fmul",
                        BinOp::Div => "fdiv",
                        _ => bail!("ICE: lane run of {op:?}"),
                    };
                    self.inst(format!("{instr} {ct} {}, {}", a[c], b[c]))
                }
                // The products; `dot_sums` adds them up.
                (LaneOp::Dot, [a, b]) => self.inst(format!("fmul {ct} {}, {}", a[c], b[c])),
                (LaneOp::Math(m), [a]) => {
                    let name = match m {
                        MathOp::Sqrt => "sqrt",
                        MathOp::Abs => "fabs",
                        _ => bail!("ICE: lane run of {m:?}"),
                    };
                    let f = match k {
                        1 => format!("@llvm.{name}.f64"),
                        _ => format!("@llvm.{name}.v{k}f64"),
                    };
                    self.intrinsics.need(format!("declare {ct} {f}({ct})"));
                    self.inst(format!("call {ct} {f}({ct} {})", a[c]))
                }
                _ => bail!("ICE: lane run {:?} with {} operands", run.op, vals.len()),
            };
            out.push(v);
        }
        match run.op {
            LaneOp::Dot => self.dot_sums(run, &out),
            _ => self.store_vector(&run.dest, run, &out),
        }
    }

    /// The products of a dot product (chunk by chunk) into their locals, and the sums lane by
    /// lane in the source's order (`((p0 + p1) + p2) + …`), so the result is the scalar code's
    /// to the bit.
    fn dot_sums(&mut self, run: &Run, products: &[String]) -> CodegenResult<()> {
        let t = scalar_type(run.ty);
        let (prods, sums) = run.scalars.split_at(run.width);
        let mut lanes = Vec::with_capacity(run.width);
        for (&(_, k), chunk) in self.chunks(run).iter().zip(products) {
            if k == 1 {
                lanes.push(chunk.clone());
                continue;
            }
            for i in 0..k {
                let ct = chunk_type(k, t);
                lanes.push(self.inst(format!("extractelement {ct} {chunk}, i64 {i}")));
            }
        }
        for (p, e) in prods.iter().zip(&lanes) {
            self.write_scalar(p, e)?;
        }
        let mut acc = lanes[0].clone();
        for (k, s) in sums.iter().enumerate() {
            acc = self.inst(format!("fadd {t} {acc}, {}", lanes[k + 1]));
            self.write_scalar(s, &acc)?;
        }
        Ok(())
    }

    fn write_scalar(&mut self, p: &Place, v: &str) -> CodegenResult<()> {
        let loc = self.place(p)?;
        self.write(loc, Val::Scalar(v.to_string()))
    }

    /// The chunks of an operand vector.
    fn vector_value(&mut self, v: &Vector, run: &Run) -> CodegenResult<Vec<String>> {
        let t = scalar_type(run.ty);
        let parts = self.chunks(run);
        let mut out = Vec::with_capacity(parts.len());
        match v {
            Vector::Slot(_) | Vector::Mem(_) => {
                let (ptr, align, tag) = self.vector_address(v, run.ty)?;
                let by_lane = matches!(v, Vector::Mem(p) if !behind_pointer(p));
                for (lane, k) in parts {
                    let ct = chunk_type(k, t);
                    if !by_lane || k == 1 {
                        let (at, a) = self.lane_address(&ptr, align, run.ty, lane);
                        out.push(self.inst(format!("load {ct}, ptr {at}, align {a}{tag}")));
                        continue;
                    }
                    let mut chunk = "poison".to_string();
                    for i in 0..k {
                        let (at, a) = self.lane_address(&ptr, align, run.ty, lane + i);
                        let x = self.inst(format!("load {t}, ptr {at}, align {a}{tag}"));
                        chunk = self.inst(format!("insertelement {ct} {chunk}, {t} {x}, i64 {i}"));
                    }
                    out.push(chunk);
                }
            }
            Vector::Splat(o) => {
                let (x, _) = self.scalar(o)?;
                for (_, k) in parts {
                    if k == 1 {
                        out.push(x.clone());
                        continue;
                    }
                    let ct = chunk_type(k, t);
                    let one = self.inst(format!("insertelement {ct} poison, {t} {x}, i64 0"));
                    out.push(self.inst(format!(
                        "shufflevector {ct} {one}, {ct} poison, <{k} x i32> zeroinitializer"
                    )));
                }
            }
            Vector::Consts(ops) => {
                let mut lanes = Vec::with_capacity(ops.len());
                for o in ops {
                    lanes.push(self.scalar(o)?.0);
                }
                for (lane, k) in parts {
                    out.push(match k {
                        1 => lanes[lane].clone(),
                        _ => {
                            let cs: Vec<String> = (lanes[lane..lane + k].iter())
                                .map(|c| format!("{t} {c}"))
                                .collect();
                            format!("<{}>", cs.join(", "))
                        }
                    });
                }
            }
        }
        Ok(out)
    }

    /// The stores of poison at function entry (`super::first`).
    pub(in crate::function) fn poison_stores(&mut self, stores: &[Run]) -> CodegenResult<()> {
        for s in stores {
            let vals = vec!["poison".to_string(); self.chunks(s).len()];
            self.store_vector(&s.dest, s, &vals)?;
        }
        Ok(())
    }

    fn store_vector(&mut self, dest: &Vector, run: &Run, vals: &[String]) -> CodegenResult<()> {
        let t = scalar_type(run.ty);
        let (ptr, align, tag) = self.vector_address(dest, run.ty)?;
        let by_lane = matches!(dest, Vector::Mem(p) if !behind_pointer(p));
        for ((lane, k), v) in self.chunks(run).into_iter().zip(vals) {
            let ct = chunk_type(k, t);
            if !by_lane || k == 1 {
                let (at, a) = self.lane_address(&ptr, align, run.ty, lane);
                self.line(format!("store {ct} {v}, ptr {at}, align {a}{tag}"));
                continue;
            }
            for i in 0..k {
                let x = self.inst(format!("extractelement {ct} {v}, i64 {i}"));
                let (at, a) = self.lane_address(&ptr, align, run.ty, lane + i);
                self.line(format!("store {t} {x}, ptr {at}, align {a}{tag}"));
            }
        }
        Ok(())
    }

    /// The address of lane `lane` of a slot or memory lanes at `ptr`, and its alignment.
    fn lane_address(&mut self, ptr: &str, align: u32, ty: Ty, lane: usize) -> (String, u32) {
        let off = lane as u64 * u64::from(ty.scalar_size().unwrap_or(8));
        match off {
            0 => (ptr.to_string(), align),
            _ => (
                self.inst(format!("getelementptr inbounds i8, ptr {ptr}, i64 {off}")),
                crate::types::offset_align(align, off),
            ),
        }
    }

    /// The address, alignment and alias tag of a slot or of memory lanes.
    fn vector_address(&mut self, v: &Vector, ty: Ty) -> CodegenResult<(String, u32, &'static str)> {
        match v {
            Vector::Slot(s) => Ok((format!("%s{s}"), ty.scalar_size().unwrap_or(8), "")),
            Vector::Mem(p) => {
                let loc = self.place(p)?;
                let (ptr, align) = self.address(&loc)?;
                Ok((ptr, align, loc.tbaa().map_or("", Access::suffix)))
            }
            Vector::Splat(Operand::Copy(_) | Operand::Const(..)) | Vector::Consts(_) => {
                bail!("ICE: lane run stores to {v:?}")
            }
        }
    }
}
