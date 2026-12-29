//! Places: resolving locals + projections to registers or memory, and reading/writing them.

use cranelift_codegen::entity::EntityRef;
use cranelift_codegen::ir::{self, types, InstBuilder, MemFlags};
use velt_vir::vir::{AggId, Place, Proj, Ty};

use super::{Loc, Storage, Translator, Val};
use crate::abi::{aggregate, cl_type, scalar_type, size_align};
use crate::CodegenResult;

/// Memory accesses may go through arbitrary (lowering-checked) pointers, so no `notrap`.
pub(super) fn mem_flags() -> MemFlags {
    MemFlags::new()
}

/// Add a field offset, rejecting offsets that do not fit Cranelift's 32-bit immediates.
pub(super) fn add_offset(offset: i32, field_offset: u32) -> CodegenResult<i32> {
    match i32::try_from(i64::from(offset) + i64::from(field_offset)) {
        Ok(o) => Ok(o),
        Err(_) => bail!("field offset too large"),
    }
}

impl Translator<'_, '_> {
    pub(super) fn place(&mut self, p: &Place) -> CodegenResult<Loc> {
        let index = p.local.0 as usize;
        let Some(decl) = self.function.locals.get(index) else {
            bail!("unknown local _{index}")
        };
        let mut proj = &p.proj[..];
        let mut loc = match self.storage[index] {
            Storage::Fields(_) => Loc::Fields(p.local, 0, decl.ty),
            Storage::Pointer(to, offset) => match proj.split_first() {
                Some((Proj::Deref(ty), rest)) => {
                    proj = rest;
                    Loc::Fields(to, offset, *ty)
                }
                _ => bail!("ICE: _{index} only names a place, and is used as a value"),
            },
            Storage::Var(v) => Loc::Var(v, decl.ty),
            Storage::Value(local) => Loc::Value(local, decl.ty),
            Storage::Slot(slot, over) => {
                let mut addr = self.builder.ins().stack_addr(types::I64, slot, 0);
                if over != 0 {
                    // Rounded up to the value's alignment: the slot has the room.
                    let up = i64::from(over - 1);
                    let sum = self.builder.ins().iadd_imm(addr, up);
                    addr = self.builder.ins().band_imm(sum, !up);
                }
                Loc::Mem(addr, 0, decl.ty)
            }
            Storage::Unit => Loc::Unit,
        };
        for proj in proj {
            loc = self.project(loc, proj)?;
        }
        match loc {
            Loc::Fields(local, offset, ty) => self.field_register(local, offset, ty),
            loc => Ok(loc),
        }
    }

    fn project(&mut self, loc: Loc, proj: &Proj) -> CodegenResult<Loc> {
        Ok(match (proj, loc) {
            (Proj::Field(n), Loc::Mem(base, offset, Ty::Agg(id))) => {
                let (field_ty, field_offset) = self.field(id, *n)?;
                Loc::Mem(base, add_offset(offset, field_offset)?, field_ty)
            }
            (Proj::Field(n), Loc::Fields(local, offset, Ty::Agg(id))) => {
                let (field_ty, field_offset) = self.field(id, *n)?;
                Loc::Fields(local, offset + field_offset, field_ty)
            }
            (Proj::Cast(id), Loc::Fields(local, offset, _)) => {
                Loc::Fields(local, offset, Ty::Agg(*id))
            }
            (Proj::Deref(pointee), l) if l.ty() == Ty::Ptr => {
                let Val::Scalar(ptr) = self.read(l)? else {
                    unreachable!("ICE: a Ptr place always reads as a scalar")
                };
                Loc::Mem(ptr, 0, *pointee)
            }
            (Proj::Cast(id), Loc::Mem(base, offset, _)) => {
                aggregate(self.program, *id)?;
                Loc::Mem(base, offset, Ty::Agg(*id))
            }
            (proj, l) => bail!(
                "invalid projection {proj:?} on a place of type {:?}",
                l.ty()
            ),
        })
    }

    fn field(&self, id: AggId, n: u32) -> CodegenResult<(Ty, u32)> {
        let layout = aggregate(self.program, id)?;
        match layout.fields.get(n as usize) {
            Some(&f) => Ok(f),
            None => bail!("aggregate `{}` has no field {n}", layout.name),
        }
    }

    pub(super) fn addr(&mut self, base: ir::Value, offset: i32) -> ir::Value {
        if offset == 0 {
            base
        } else {
            self.builder.ins().iadd_imm(base, i64::from(offset))
        }
    }

    pub(super) fn read(&mut self, loc: Loc) -> CodegenResult<Val> {
        Ok(match loc {
            Loc::Var(v, _) => Val::Scalar(self.builder.use_var(v)),
            Loc::Value(local, ty) => match self.values[local as usize] {
                Some(v) => Val::Scalar(v),
                None => {
                    // Read before its assignment in translation order: this attempt is
                    // discarded (see the module docs), so any value of the right type will do.
                    self.demote.push(local);
                    Val::Scalar(self.zero(scalar_type(ty)))
                }
            },
            Loc::Mem(base, offset, ty) => match ty {
                Ty::Agg(_) => Val::Agg(self.addr(base, offset)),
                Ty::Unit => Val::Unit,
                scalar => {
                    let t = scalar_type(scalar);
                    Val::Scalar(self.builder.ins().load(t, mem_flags(), base, offset))
                }
            },
            Loc::Fields(local, _, Ty::V128) => Val::Scalar(self.pack(local)?),
            Loc::Fields(local, offset, Ty::F64) => {
                let bits = self.field_register(local, offset, Ty::U64)?;
                let Val::Scalar(word) = self.read(bits)? else {
                    bail!("ICE: result payload is not a word");
                };
                Val::Scalar(self.builder.ins().bitcast(types::F64, mem_flags(), word))
            }
            Loc::Fields(local, offset, ty) => Val::Fields(self.read_fields(local, offset, ty)?),
            Loc::Unit => Val::Unit,
        })
    }

    /// A zero of type `t`.
    fn zero(&mut self, t: ir::Type) -> ir::Value {
        if t == types::F32 {
            self.builder.ins().f32const(0.0)
        } else if t == types::F64 {
            self.builder.ins().f64const(0.0)
        } else if t.is_vector() {
            self.zero_vector()
        } else {
            self.builder.ins().iconst(t, 0)
        }
    }

    fn check_scalar_type(&self, v: ir::Value, ty: Ty) -> CodegenResult<()> {
        let have = self.builder.func.dfg.value_type(v);
        match cl_type(ty) {
            Some(want) if want == have => Ok(()),
            _ => bail!("type mismatch: cannot store a {have} value into a place of type {ty:?}"),
        }
    }

    pub(super) fn write(&mut self, loc: Loc, val: Val) -> CodegenResult<()> {
        match (loc, val) {
            (Loc::Var(v, ty), Val::Scalar(x)) => {
                self.check_scalar_type(x, ty)?;
                self.builder.def_var(v, x);
                if let Some(&(slot, at)) = self.shadows.by_var.get(&v.index()) {
                    self.builder.ins().stack_store(x, slot, at);
                }
            }
            (Loc::Value(local, ty), Val::Scalar(x)) => {
                self.check_scalar_type(x, ty)?;
                if self.values[local as usize].replace(x).is_some() {
                    self.demote.push(local);
                }
                if let Some(&(slot, at)) = self.shadows.by_local.get(&local) {
                    self.builder.ins().stack_store(x, slot, at);
                }
            }
            (Loc::Mem(base, offset, Ty::Agg(id)), Val::Agg(src)) => {
                let (size, align) = size_align(self.program, Ty::Agg(id))?;
                let dst = self.addr(base, offset);
                // May alias (e.g. `x = x`), so allow overlap.
                self.copy(dst, src, u64::from(size), align, false);
            }
            (Loc::Mem(base, offset, ty), Val::Scalar(x)) => {
                self.check_scalar_type(x, ty)?;
                self.builder.ins().store(mem_flags(), x, base, offset);
            }
            (Loc::Mem(base, offset, Ty::Agg(_)), Val::Fields(values)) => {
                for &(at, _, v) in values.as_slice() {
                    let at = add_offset(offset, at)?;
                    self.builder.ins().store(mem_flags(), v, base, at);
                }
            }
            (Loc::Fields(local, offset, Ty::F64), Val::Scalar(value)) => {
                let bits = self.field_register(local, offset, Ty::U64)?;
                let word = self.builder.ins().bitcast(types::I64, mem_flags(), value);
                self.write(bits, Val::Scalar(word))?;
            }
            (Loc::Fields(local, _, Ty::V128), Val::Scalar(vector)) => {
                self.check_scalar_type(vector, Ty::V128)?;
                self.unpack(local, vector)?;
            }
            (Loc::Fields(local, offset, ty @ Ty::Agg(_)), Val::Agg(src)) => {
                self.write_fields((local, offset, ty), |t, at, ty| {
                    let at = add_offset(0, at)?;
                    let field = scalar_type(ty);
                    Ok(t.builder.ins().load(field, mem_flags(), src, at))
                })?;
            }
            (Loc::Fields(local, offset, ty @ Ty::Agg(_)), Val::Fields(values)) => {
                self.write_fields((local, offset, ty), |_, at, ty| {
                    match values.as_slice().iter().find(|v| (v.0, v.1) == (at, ty)) {
                        Some(v) => Ok(v.2),
                        None => bail!("ICE: a struct without a {ty:?} at {at} is assigned"),
                    }
                })?;
            }
            (Loc::Unit, _) | (_, Val::Unit) => {}
            (l, _) => bail!("value/place kind mismatch for a place of type {:?}", l.ty()),
        }
        Ok(())
    }

    /// Copy `size` bytes; small copies are inlined, large ones call memcpy/memmove.
    pub(super) fn copy(
        &mut self,
        dst: ir::Value,
        src: ir::Value,
        size: u64,
        align: u32,
        non_overlapping: bool,
    ) {
        if size == 0 {
            return;
        }
        // `emit_small_memory_copy` requires align <= the largest power of two dividing `size`.
        let size_pow2 = 1u64 << size.trailing_zeros().min(7);
        let align = u64::from(align.max(1)).min(size_pow2) as u8;
        self.builder.emit_small_memory_copy(
            self.frontend_config,
            dst,
            src,
            size,
            align,
            align,
            non_overlapping,
            mem_flags(),
        );
    }
}
