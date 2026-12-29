//! Small structs in registers, one per field.
//!
//! An aggregate local lives in a stack slot, so a `struct` of a few numbers was written there and
//! read back for every operation. At a call it was worse: a struct of at most 16 bytes is returned
//! as the `V128` of its bytes (velt_vir `lower/ret_abi.rs`), so its fields were stored one by one
//! and loaded together, which a processor can't forward from the smaller stores (#6182). LLVM's
//! scalar replacement takes such locals apart; Cranelift has none, and velt_opt's `sroa` runs in
//! release builds only and keeps a slot that a `V128` is returned through.
//!
//! [`split`] finds the aggregate locals that can be their fields instead: at most [`MAX_FIELDS`]
//! numbers and booleans, nested structs included, where every access names whole fields or all of
//! the local. Their address may be taken into pointers that are only dereferenced (`p = &x`,
//! `q = p`, `(*q as T).0`: how lowering passes a `this` or an out-pointer along); such a pointer
//! is a name of the place it points to and holds no register. The 16-byte slot of a result is
//! taken apart as the struct it is viewed as, and its `V128` is put together from the fields, or
//! taken apart into them, in a vector register ([`Translator::pack`], [`Translator::unpack`]).
//!
//! A local that debug info describes, or that a described pointer points to, also keeps its slot:
//! each write of a field goes there too, as for described scalars (module docs of `function`).

use cranelift_codegen::ir::{self, types, InstBuilder};
use velt_vir::vir::{self, AggId, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty};

use super::{Loc, Storage, Translator, Val};
use crate::abi::scalar_type;
use crate::CodegenResult;

/// Structs of more fields stay in memory: they are mostly copied, and each field takes a register.
pub(super) const MAX_FIELDS: usize = 4;

/// A struct assigned more than once stays in memory in a function of more blocks than this, and past
/// [`MAX_TABLE`]: `cranelift_frontend` keeps a table of the blocks for each such variable (module
/// docs of `function`), and values that live across thousands of blocks take the register
/// allocator more than its share of time (twice the time for 4,000 `if`s that assign one struct).
const MAX_BLOCKS: usize = 4096;

/// The most entries of those tables for the fields of a function's structs.
const MAX_TABLE: usize = 4_000_000;

/// A scalar field: its offset in the local, and its type.
pub(super) type Field = (u32, Ty);

/// The fields a split local consists of, in offset order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fields {
    len: u8,
    result: bool,
    at: [Field; MAX_FIELDS],
}

impl Fields {
    const NONE: Fields = Fields {
        len: 0,
        result: false,
        at: [(0, Ty::Unit); MAX_FIELDS],
    };

    pub(super) fn as_slice(&self) -> &[Field] {
        &self.at[..usize::from(self.len)]
    }

    fn push(&mut self, field: Field) -> Option<()> {
        *self.at.get_mut(usize::from(self.len))? = field;
        self.len += 1;
        Some(())
    }

    /// The indexes of the fields of `ty` at `offset`, when it is made of fields of this local.
    pub(super) fn of(
        &self,
        program: &vir::Program,
        offset: u32,
        ty: Ty,
    ) -> Option<std::ops::Range<usize>> {
        let fields = self.as_slice();
        let first = fields.iter().position(|f| f.0 == offset)?;
        let Ty::Agg(id) = ty else {
            // Both result arms occupy the same full register. A float
            // needs a bitcast on access, never a numeric conversion.
            let payload = self.result && offset == 8 && matches!(ty, Ty::I64 | Ty::Ptr | Ty::F64);
            return (fields[first].1 == ty || payload).then_some(first..first + 1);
        };
        let mut want = Fields::NONE;
        flatten(program, id, offset, &mut want)?;
        let range = first..first + want.as_slice().len();
        (fields.get(range.clone()) == Some(want.as_slice())).then_some(range)
    }
}

/// The scalar fields of aggregate `id` at `offset`, through nested ones, onto `out`; `None` when it
/// is not made of numbers and booleans alone, or has too many. As in velt_opt's `sroa`, the fields
/// must hold every byte but padding: an enum's payload is only reachable through its variants.
fn flatten(program: &vir::Program, id: AggId, offset: u32, out: &mut Fields) -> Option<()> {
    let layout = program.aggs.get(id.0 as usize)?;
    if layout.align > super::SLOT_ALIGN_MAX || id == vir::STR_AGG {
        return None;
    }
    let mut end = 0;
    for &(ty, at) in &layout.fields {
        let (size, align) = match ty {
            Ty::Agg(inner) => {
                flatten(program, inner, offset.checked_add(at)?, out)?;
                let inner = &program.aggs[inner.0 as usize];
                (inner.size, inner.align)
            }
            Ty::Unit | Ty::V128 | Ty::Ptr => return None,
            scalar => {
                out.push((offset.checked_add(at)?, scalar))?;
                (scalar.scalar_size()?, scalar.scalar_align()?)
            }
        };
        // A gap is padding only if the field could not have started earlier.
        if at < end || at - end >= align.max(1) {
            return None;
        }
        end = at + size;
    }
    (layout.size >= end && layout.size - end < layout.align.max(1)).then_some(())
}

/// Whether `id` is the slot a small struct is returned through: one `V128` and nothing else.
fn is_slot(program: &vir::Program, id: AggId) -> bool {
    (program.aggs.get(id.0 as usize)).is_some_and(|a| a.size == 16 && a.fields == [(Ty::V128, 0)])
}

/// What [`split`] found.
#[derive(Default)]
pub(super) struct Split {
    /// Per local, its fields when it is split. Empty when no local is, as `pointers`.
    pub(super) fields: Vec<Option<Fields>>,
    /// Per local, the local and offset it points to when it is a pointer that only names a place
    /// in a split local.
    pub(super) pointers: Vec<Option<(Local, u32)>>,
    /// Per field, in the order of the split locals and their fields: whether it is assigned once,
    /// and so before every read of it.
    pub(super) once: Vec<bool>,
}

/// How a place uses a local that may be split.
enum Use {
    /// It names another local's memory, or goes through a pointer read from a field.
    Elsewhere,
    /// `ty` at the offset in the local.
    At(Local, u32, Ty),
    /// The pointer to it, itself.
    Pointer(Local),
}

/// The locals of `function` that can be their fields.
pub(super) fn split(program: &vir::Program, function: &vir::Function) -> Split {
    let mut scan = Scan::new(program, function);
    if !scan.fields.iter().any(Option::is_some) {
        return Split::default();
    }
    scan.find_pointers();
    scan.view_slots();
    scan.check();
    scan.finish()
}

struct Scan<'a> {
    program: &'a vir::Program,
    function: &'a vir::Function,
    /// Per local: its fields, while nothing rules it out. A result's slot has none until
    /// `view_slots` finds the struct in it.
    fields: Vec<Option<Fields>>,
    pointers: Vec<Option<(Local, u32)>>,
    /// Per local: whether it is a pointer to all of a candidate, not to a field of it.
    whole: Vec<bool>,
    /// Per local and field: how often it is written.
    writes: Vec<[u32; MAX_FIELDS]>,
}

impl<'a> Scan<'a> {
    fn new(program: &'a vir::Program, function: &'a vir::Function) -> Self {
        let params = function.params.len();
        let fields = (function.locals.iter().enumerate())
            .map(|(i, l)| {
                let Ty::Agg(id) = l.ty else { return None };
                if i < params {
                    return None;
                }
                if is_slot(program, id) {
                    return Some(Fields::NONE);
                }
                let mut fields = Fields::NONE;
                flatten(program, id, 0, &mut fields)?;
                fields.result = program.result_words(l.ty);
                (fields.len > 0).then_some(fields)
            })
            .collect();
        Scan {
            program,
            function,
            fields,
            pointers: vec![],
            whole: vec![],
            writes: vec![],
        }
    }

    fn stmts(&self) -> impl Iterator<Item = &'a Stmt> {
        self.function.blocks.iter().flat_map(|b| &b.stmts)
    }

    /// The pointers assigned once, from the address of a place in a candidate or from another such
    /// pointer.
    fn find_pointers(&mut self) {
        let n = self.function.locals.len();
        self.pointers = vec![None; n];
        self.whole = vec![false; n];
        let mut defs = vec![0u32; n];
        let mut taken = vec![false; n];
        let mut count = |p: &Place| {
            if let (true, Some(d)) = (p.proj.is_empty(), defs.get_mut(p.local.0 as usize)) {
                *d += 1;
            }
        };
        let mut from = vec![];
        for s in self.stmts() {
            let Stmt::Assign(dst, rv) = s else { continue };
            count(dst);
            if let Rvalue::AddrOf(p) = rv {
                if let (true, Some(t)) = (p.proj.is_empty(), taken.get_mut(p.local.0 as usize)) {
                    *t = true;
                }
            }
            if dst.proj.is_empty() && matches!(rv, Rvalue::AddrOf(_) | Rvalue::Use(_)) {
                from.push((dst.local, rv));
            }
        }
        for b in &self.function.blocks {
            if let Terminator::Call { dest: Some(d), .. } = &b.term {
                count(d);
            }
        }
        from.retain(|(p, _)| {
            let i = p.0 as usize;
            i >= self.function.params.len()
                && defs.get(i) == Some(&1)
                && !taken[i]
                && self.function.locals[i].ty == Ty::Ptr
        });
        // A pointer's own source comes before it, but for blocks laid out in another order: what a
        // few rounds don't reach keeps its register, and rules out the local it points to.
        for _ in 0..4 {
            let mut found = false;
            for (p, rv) in &from {
                if self.pointers[p.0 as usize].is_some() {
                    continue;
                }
                let to = match rv {
                    Rvalue::AddrOf(place) => match self.view(place) {
                        Use::At(local, offset, _) => Some((local, offset)),
                        _ => None,
                    },
                    Rvalue::Use(Operand::Copy(q)) if q.proj.is_empty() => {
                        self.pointers.get(q.local.0 as usize).copied().flatten()
                    }
                    _ => None,
                };
                let whole = match rv {
                    Rvalue::AddrOf(place) | Rvalue::Use(Operand::Copy(place)) => {
                        self.is_whole(place)
                    }
                    _ => false,
                };
                self.pointers[p.0 as usize] = to;
                self.whole[p.0 as usize] = whole;
                found |= to.is_some();
            }
            if !found {
                break;
            }
        }
    }

    /// What `p` names, when it is in a candidate.
    fn view(&self, p: &Place) -> Use {
        let i = p.local.0 as usize;
        let (local, mut offset, mut ty, rest) = match self.pointers.get(i).copied().flatten() {
            Some((local, offset)) => match p.proj.split_first() {
                None => return Use::Pointer(local),
                Some((Proj::Deref(ty), rest)) => (local, offset, *ty, rest),
                // Not a place: rule the local out.
                Some(_) => return Use::Pointer(local),
            },
            None => match (self.fields.get(i), self.function.locals.get(i)) {
                (Some(Some(_)), Some(l)) => (p.local, 0, l.ty, &p.proj[..]),
                _ => return Use::Elsewhere,
            },
        };
        for proj in rest {
            match (proj, ty) {
                (Proj::Field(n), Ty::Agg(id)) => {
                    let field = (self.program.aggs.get(id.0 as usize))
                        .and_then(|a| a.fields.get(*n as usize));
                    let Some(&(t, at)) = field else {
                        return Use::Pointer(local);
                    };
                    (offset, ty) = (offset.saturating_add(at), t);
                }
                (Proj::Cast(id), _) => ty = Ty::Agg(*id),
                // Through a pointer held in the local: a struct with one is no candidate.
                _ => return Use::Pointer(local),
            }
        }
        Use::At(local, offset, ty)
    }

    /// Whether `p` names all of a candidate or a pointer to all of it, viewed as any type.
    fn is_whole(&self, p: &Place) -> bool {
        let i = p.local.0 as usize;
        let named = matches!(self.fields.get(i), Some(Some(_)));
        (named || self.whole.get(i) == Some(&true))
            && !p.proj.iter().any(|q| matches!(q, Proj::Field(_)))
    }

    /// Give each result's slot the fields of the struct it holds. Its `V128` is only those fields
    /// afterwards, so every view of all the slot must be of the same ones: a slot seen as two
    /// structs, or as one that can't be split, stays in memory.
    fn view_slots(&mut self) {
        let mut seen = vec![];
        self.places(&mut |scan, p, _| {
            // `(_s as Vec2).0`, `(*p as Vec2).0` with `p = &_s`: the first struct it names.
            let (Use::At(local, ..), Some(Proj::Cast(id) | Proj::Deref(Ty::Agg(id)))) =
                (scan.view(p), p.proj.first())
            else {
                return;
            };
            let slot = &scan.function.locals[local.0 as usize];
            let is_slot = |ty| matches!(ty, Ty::Agg(s) if is_slot(scan.program, s));
            let whole = scan.is_whole(&Place::local(p.local));
            if whole && is_slot(slot.ty) && !is_slot(Ty::Agg(*id)) {
                seen.push((local, *id));
            }
        });
        for (local, id) in seen {
            let mut found = Fields::NONE;
            let split = flatten(self.program, id, 0, &mut found).is_some();
            let fields = &mut self.fields[local.0 as usize];
            *fields = fields
                .filter(|f| split && (f.len == 0 || *f == found))
                .map(|_| found);
        }
        for f in &mut self.fields {
            *f = f.filter(|f| f.len > 0);
        }
    }

    /// Rule out the locals with an access that is not of whole fields, and count the writes.
    fn check(&mut self) {
        self.writes = vec![[0; MAX_FIELDS]; self.fields.len()];
        let mut bad: Vec<Local> = vec![];
        let mut writes = std::mem::take(&mut self.writes);
        self.places(&mut |scan, p, access| match scan.view(p) {
            Use::Elsewhere => {}
            Use::Pointer(local) => {
                if access != Access::PointerCopy {
                    bad.push(local);
                }
            }
            Use::At(local, offset, ty) => {
                let Some(fields) = &scan.fields[local.0 as usize] else {
                    return;
                };
                let range = match (ty, access) {
                    // Its pointer names the place: no access of the fields.
                    (_, Access::Address(true)) => return,
                    (_, Access::Address(false)) => None,
                    (Ty::Unit, _) => return,
                    // The whole of it, in a vector register.
                    (Ty::V128, _) if offset == 0 && fits_vector(fields) => {
                        Some(0..fields.as_slice().len())
                    }
                    // A call or return moves both result words.
                    (Ty::Agg(_), Access::Operand | Access::Result)
                        if fields.result && offset == 0 && scan.program.result_words(ty) =>
                    {
                        Some(0..2)
                    }
                    // Only an assignment moves an ordinary struct.
                    (Ty::Agg(_), Access::Operand | Access::Result) => None,
                    (Ty::Agg(id), Access::Build(built)) if built != id => None,
                    _ => fields.of(scan.program, offset, ty),
                };
                match range {
                    None => bad.push(local),
                    Some(range) if access.writes() => {
                        let writes = &mut writes[local.0 as usize];
                        if range.len() < fields.as_slice().len() {
                            // Writing one field counts as assigning the local (vir.rs
                            // invariant 6), so another may be read where nothing assigned it.
                            writes.fill(2);
                        }
                        for w in &mut writes[range] {
                            *w = w.saturating_add(1);
                        }
                    }
                    Some(_) => {}
                }
            }
        });
        for local in bad {
            self.fields[local.0 as usize] = None;
        }
        self.writes = writes;
    }

    fn finish(self) -> Split {
        let mut fields = self.fields;
        let once_of = |fields: &[Option<Fields>]| -> Vec<bool> {
            (fields.iter().zip(&self.writes))
                .filter_map(|(f, w)| f.as_ref().map(|f| &w[..f.as_slice().len()]))
                .flatten()
                .map(|&w| w == 1)
                .collect()
        };
        let mut once = once_of(&fields);
        let blocks = self.function.blocks.len();
        let variables = once.iter().filter(|o| !**o).count();
        if variables > 0 && (blocks > MAX_BLOCKS || variables * blocks > MAX_TABLE) {
            for (f, w) in fields.iter_mut().zip(&self.writes) {
                *f = f.filter(|f| w[..f.as_slice().len()].iter().all(|&w| w == 1));
            }
            once = once_of(&fields);
        }
        let pointers = (self.pointers.into_iter())
            .map(|p| p.filter(|(local, _)| fields[local.0 as usize].is_some()))
            .collect();
        Split {
            fields,
            pointers,
            once,
        }
    }

    /// Every place of the function, with how it is used.
    fn places(&self, f: &mut dyn FnMut(&Self, &Place, Access)) {
        let mut operand = |op: &Operand, access: Access| {
            if let Operand::Copy(p) = op {
                f(self, p, access);
            }
        };
        for block in &self.function.blocks {
            for s in &block.stmts {
                let (dst, rv) = match s {
                    Stmt::Nop => continue,
                    Stmt::MemCopy { dst, src, .. } => {
                        operand(dst, Access::Operand);
                        operand(src, Access::Operand);
                        continue;
                    }
                    Stmt::MemCopyDyn { dst, src, len, .. } => {
                        [dst, src, len]
                            .into_iter()
                            .for_each(|o| operand(o, Access::Operand));
                        continue;
                    }
                    Stmt::MemSet { dst, byte, len } => {
                        [dst, byte, len]
                            .into_iter()
                            .for_each(|o| operand(o, Access::Operand));
                        continue;
                    }
                    Stmt::Assign(dst, rv) => (dst, rv),
                };
                let named = dst.proj.is_empty() && self.pointers[dst.local.0 as usize].is_some();
                let mut write = Access::Write;
                match rv {
                    Rvalue::Use(op) => {
                        let read = if named {
                            Access::PointerCopy
                        } else {
                            Access::Read
                        };
                        operand(op, read);
                    }
                    Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => operand(a, Access::Operand),
                    Rvalue::Binary(_, a, b) => {
                        [a, b].into_iter().for_each(|o| operand(o, Access::Operand));
                    }
                    Rvalue::Aggregate(id, ops) => {
                        ops.iter().for_each(|o| operand(o, Access::Read));
                        write = Access::Build(*id);
                    }
                    Rvalue::Intrinsic(_, ops) => {
                        ops.iter().for_each(|o| operand(o, Access::Operand));
                    }
                    Rvalue::AddrOf(p) => {
                        operand(&Operand::Copy(p.clone()), Access::Address(named));
                    }
                }
                if !named {
                    operand(&Operand::Copy(dst.clone()), write);
                }
            }
            match &block.term {
                Terminator::Branch { cond: op, .. }
                | Terminator::Switch { value: op, .. }
                | Terminator::Return(op) => operand(op, Access::Operand),
                Terminator::Call {
                    callee, args, dest, ..
                } => {
                    if let vir::Callee::Ptr(through) = callee {
                        operand(&through.target, Access::Operand);
                    }
                    args.iter().for_each(|a| operand(a, Access::Operand));
                    if let Some(d) = dest {
                        operand(&Operand::Copy(d.clone()), Access::Result);
                    }
                }
                Terminator::Goto(_) | Terminator::Unreachable => {}
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    /// Read by an assignment, which moves structs too.
    Read,
    /// Read as a scalar.
    Operand,
    /// Copied into a pointer that only names a place.
    PointerCopy,
    /// Its address taken, into a pointer that only names a place or not.
    Address(bool),
    Write,
    /// Written by `Rvalue::Aggregate` of this layout.
    Build(AggId),
    /// Written by a call.
    Result,
}

impl Access {
    fn writes(self) -> bool {
        matches!(self, Access::Write | Access::Build(_) | Access::Result)
    }
}

/// Whether the fields are lanes of one 16-byte vector.
fn fits_vector(fields: &Fields) -> bool {
    fields.as_slice().iter().all(|&(at, ty)| {
        let size = ty.scalar_size().unwrap_or(0);
        size > 0 && at % size == 0 && at + size <= 16
    })
}

/// The vector type whose lanes are of `ty`, and the lane at `offset`.
fn lane(offset: u32, ty: Ty) -> (ir::Type, u8) {
    let lane = scalar_type(ty);
    let vector = match lane {
        types::I8 => types::I8X16,
        types::I16 => types::I16X8,
        types::I32 => types::I32X4,
        types::I64 => types::I64X2,
        types::F32 => types::F32X4,
        _ => types::F64X2,
    };
    (vector, (offset / lane.bytes()) as u8)
}

/// The values of a split local's fields, or of a struct in it: the offset of each in the struct.
#[derive(Clone, Copy)]
pub(super) struct Values {
    len: u8,
    at: [(u32, Ty, ir::Value); MAX_FIELDS],
}

impl Values {
    pub(super) fn as_slice(&self) -> &[(u32, Ty, ir::Value)] {
        &self.at[..usize::from(self.len)]
    }
}

/// Where a split local's fields live: each in storage of its own.
#[derive(Clone, Copy)]
pub(super) struct FieldStorage {
    pub(super) fields: Fields,
    pub(super) at: [Storage; MAX_FIELDS],
}

/// The place of a field in `storage`.
fn register(storage: Storage, ty: Ty) -> CodegenResult<Loc> {
    match storage {
        Storage::Var(v) => Ok(Loc::Var(v, ty)),
        Storage::Value(id) => Ok(Loc::Value(id, ty)),
        _ => bail!("ICE: a field of type {ty:?} is in no register"),
    }
}

impl Translator<'_, '_> {
    /// `ty` at `offset` of a split local: a field's register, or the place of several fields.
    pub(super) fn field_register(&self, local: Local, offset: u32, ty: Ty) -> CodegenResult<Loc> {
        if matches!(ty, Ty::Agg(_) | Ty::V128) {
            return Ok(Loc::Fields(local, offset, ty));
        }
        if ty == Ty::Unit {
            return Ok(Loc::Unit);
        }
        match self.fields_at(local, offset, ty)?.next() {
            Some((_, _, Ty::U64)) if ty == Ty::F64 => Ok(Loc::Fields(local, offset, ty)),
            Some((storage, _, _)) => register(storage, ty),
            None => bail!("ICE: no field of _{} at {offset}", local.0),
        }
    }

    /// The fields of `ty` at `offset` of a split local: the storage of each, its offset in `ty`
    /// and its type.
    fn fields_at(
        &self,
        local: Local,
        offset: u32,
        ty: Ty,
    ) -> CodegenResult<impl Iterator<Item = (Storage, u32, Ty)> + use<>> {
        let Some(Storage::Fields(n)) = self.storage.get(local.0 as usize) else {
            bail!("ICE: _{} is not split into its fields", local.0)
        };
        let split = self.fields[*n as usize];
        let range = match ty {
            Ty::V128 => 0..split.fields.as_slice().len(),
            _ => match split.fields.of(self.program, offset, ty) {
                Some(range) => range,
                None => bail!(
                    "ICE: no field of _{} at {offset} is of type {ty:?}",
                    local.0
                ),
            },
        };
        Ok(range.map(move |i| {
            let (at, ty) = split.fields.at[i];
            (split.at[i], at - offset, ty)
        }))
    }

    /// Read the struct `ty` at `offset` of a split local.
    pub(super) fn read_fields(
        &mut self,
        local: Local,
        offset: u32,
        ty: Ty,
    ) -> CodegenResult<Values> {
        let unset = ir::Value::from_u32(0);
        let mut values = Values {
            len: 0,
            at: [(0, Ty::Unit, unset); MAX_FIELDS],
        };
        for (storage, at, ty) in self.fields_at(local, offset, ty)? {
            let Val::Scalar(v) = self.read(register(storage, ty)?)? else {
                bail!("ICE: a field of type {ty:?} is no scalar")
            };
            values.at[usize::from(values.len)] = (at, ty, v);
            values.len += 1;
        }
        Ok(values)
    }

    /// Write the fields of the struct `ty` at `offset` of a split local; `value` gives each, by its
    /// offset in the struct.
    pub(super) fn write_fields(
        &mut self,
        (local, offset, ty): (Local, u32, Ty),
        mut value: impl FnMut(&mut Self, u32, Ty) -> CodegenResult<ir::Value>,
    ) -> CodegenResult<()> {
        for (storage, at, ty) in self.fields_at(local, offset, ty)? {
            let v = value(self, at, ty)?;
            self.write(register(storage, ty)?, Val::Scalar(v))?;
        }
        Ok(())
    }

    /// The `V128` of a split local's bytes.
    pub(super) fn pack(&mut self, local: Local) -> CodegenResult<ir::Value> {
        let values = self.read_fields(local, 0, Ty::V128)?;
        let mut vector = None;
        for &(at, ty, v) in values.as_slice() {
            let (lanes, i) = lane(at, ty);
            vector = Some(match vector {
                // Cranelift's x86-64 moves no narrower integers into a vector.
                None if i == 0 && matches!(scalar_type(ty), types::I8 | types::I16) => {
                    let wide = self.builder.ins().uextend(types::I32, v);
                    self.builder.ins().scalar_to_vector(types::I32X4, wide)
                }
                None if i == 0 => self.builder.ins().scalar_to_vector(lanes, v),
                _ => {
                    let whole = match vector {
                        Some(x) => x,
                        None => self.zero_vector(),
                    };
                    let whole = self.lanes_of(whole, lanes);
                    self.builder.ins().insertlane(whole, v, i)
                }
            });
        }
        match vector {
            Some(v) => Ok(self.lanes_of(v, types::I8X16)),
            None => bail!("ICE: _{} is split into no fields", local.0),
        }
    }

    /// Set a split local's fields to the lanes of the `V128` `vector`.
    pub(super) fn unpack(&mut self, local: Local, vector: ir::Value) -> CodegenResult<()> {
        self.write_fields((local, 0, Ty::V128), |t, at, ty| {
            let (lanes, i) = lane(at, ty);
            let v = t.lanes_of(vector, lanes);
            Ok(t.builder.ins().extractlane(v, i))
        })
    }
}
