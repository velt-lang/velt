//! Translation of one VIR function into Cranelift IR.
//!
//! Scalar locals whose address is never taken live in registers: a local assigned exactly once
//! is the SSA value of its assignment (`Storage::Value`), any other becomes a
//! `cranelift_frontend::Variable` (SSA construction is left to `FunctionBuilder`). So does a struct
//! of up to four numbers whose address goes nowhere, one register per field (`fields`). Other
//! aggregates and address-taken scalars live in explicit stack slots. A scalar local that holds a source
//! variable for debuggers (`LocalDecl::debug`, debug builds, where the object gets DWARF
//! variables: `debug_info::describes_variables`) stays in a register for its reads, and each
//! write also goes to a shadow stack slot, which debug info names: one store per assignment,
//! where a slot of its own cost a load at every use. The slots debug info names are keyed by
//! the local's index, so debug_info finds them in the compiled frame; other memory locals share
//! slots when their live ranges are disjoint (`slots`). Submodules handle one concern each on
//! the shared `Translator`.
//!
//! Why single assignments bypass `Variable`: `FunctionBuilder` keeps, per variable, a table
//! indexed by block, so its memory grows with variables × blocks. VIR names every temporary, so
//! a long function (one `main` of thousands of statements) has tens of thousands of both and
//! needed gigabytes. A local assigned once is safe to use directly: `velt_vir::verify` checks
//! definite assignment, so its only assignment dominates every reachable read. Blocks are
//! translated in VIR order, which need not follow dominance; a read that comes before the
//! assignment in that order (or a second assignment the count missed) is recorded, and the
//! function is translated again with those locals as variables.

mod atomic;
mod binary;
mod cast;
mod eh_pads;
mod fields;
mod half;
mod operand;
mod place;
mod rounding;
mod simd;
mod simd_half;
mod simd_partial;
mod simd_wide;
mod slots;
#[cfg(test)]
mod slots_tests;
mod stmt;
#[cfg(test)]
mod storage_tests;
mod target;
mod terminator;
mod tls;
mod variadic;

use rustc_hash::FxHashMap;

use cranelift_codegen::entity::EntityRef;
use cranelift_codegen::ir::{self, InstBuilder, StackSlotData, StackSlotKey, StackSlotKind};
use cranelift_codegen::isa::TargetFrontendConfig;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataId, FuncId};
use target_lexicon::{Architecture, BinaryFormat};
use velt_vir::vir::{self, BlockId, Place, Proj, Rvalue, SrcLoc, Stmt, Terminator, Ty};

use crate::abi::{scalar_type, size_align};
use crate::dev::notes::{NoteIn, Started};
use crate::module::Declarations;
use crate::CodegenResult;

pub(crate) use target::{LibFunction, Target};

/// Where a local lives.
#[derive(Clone, Copy)]
enum Storage {
    Var(Variable),
    /// Assigned exactly once: the value of that assignment, once translated (`Translator::values`).
    Value(u32),
    /// A stack slot, and for a value aligned above the 16 bytes Cranelift aligns a slot to (an
    /// `@align(32)` struct) that alignment: the slot has room to round its address up to it
    /// (`Translator::place`), as C code given the address may rely on it (#3539). 0 otherwise.
    Slot(ir::StackSlot, u32),
    /// A small struct kept in registers: its entry in `Translator::fields`.
    Fields(u32),
    /// A pointer that only names the place at this offset of such a struct (`fields`).
    Pointer(vir::Local, u32),
    Unit,
}

/// The most a stack slot is aligned to from the frame's start, in bytes.
const SLOT_ALIGN_MAX: u32 = 16;

/// A resolved place.
#[derive(Clone, Copy)]
enum Loc {
    Var(Variable, Ty),
    /// A single-assignment local (`Storage::Value`).
    Value(u32, Ty),
    /// Memory at `base + offset` holding a value of type `Ty`.
    Mem(ir::Value, i32, Ty),
    /// The struct at this offset of a local kept in registers (`Storage::Fields`), or the `V128`
    /// of all its bytes.
    Fields(vir::Local, u32, Ty),
    Unit,
}

impl Loc {
    fn ty(&self) -> Ty {
        match *self {
            Loc::Var(_, t) | Loc::Value(_, t) | Loc::Mem(_, _, t) | Loc::Fields(_, _, t) => t,
            Loc::Unit => Ty::Unit,
        }
    }
}

/// A computed value.
#[derive(Clone, Copy)]
enum Val {
    Scalar(ir::Value),
    /// Address of an aggregate in memory (copying it means memcpy).
    Agg(ir::Value),
    /// An aggregate read from registers.
    Fields(fields::Values),
    Unit,
}

/// Per-function translation state.
struct Translator<'a, 'b> {
    module: &'a Target<'a>,
    program: &'a vir::Program,
    decls: &'a Declarations,
    /// A C library function the module has not declared yet, which the function calls (the
    /// translation then fails, see `Translation::NeedsLib`).
    needs: Option<LibFunction>,
    function: &'a vir::Function,
    builder: FunctionBuilder<'b>,
    frontend_config: TargetFrontendConfig,
    blocks: Vec<ir::Block>,
    storage: Vec<Storage>,
    /// The structs kept in registers (`Storage::Fields`).
    fields: Vec<fields::FieldStorage>,
    /// Per local, then per field of the structs kept in registers: the value of a
    /// `Storage::Value` one once its assignment is translated.
    values: Vec<Option<ir::Value>>,
    /// `Storage::Value` locals read before their assignment, or assigned twice, in translation
    /// order: translated again as variables.
    demote: Vec<u32>,
    func_refs: FxHashMap<FuncId, ir::FuncRef>,
    /// Function refs used only to take addresses (see `far_addresses`).
    addr_refs: FxHashMap<FuncId, ir::FuncRef>,
    data_refs: FxHashMap<DataId, ir::GlobalValue>,
    /// Materialize symbol addresses with absolute relocations instead of PC-relative page
    /// addressing: cranelift-object cannot emit ADRP relocations for aarch64 COFF.
    far_addresses: bool,
    /// `floor`/`ceil`/`trunc` are instructions (not C runtime calls) on this ISA (`rounding`).
    rounding_instructions: bool,
    /// Whether any byte shuffle is an instruction (`simd::has_byte_shuffles`).
    byte_shuffles: bool,
    /// Source locations of the instructions (debug info; empty when the VIR has none): a
    /// Cranelift `SourceLoc` is an index into this table.
    srclocs: Vec<SrcLoc>,
    srcloc_ids: FxHashMap<SrcLoc, u32>,
    /// Shadow slots of described scalar locals (see the module docs), by local; and of those
    /// stored as `Variable`s, by variable index.
    shadows: Shadows,
    /// The exception a landing block received, for `velt_eh_resume` (terminator.rs).
    exn: Option<Variable>,
    /// The landing block of each pad a `try_call` unwinds to, by VIR block.
    landings: FxHashMap<u32, ir::Block>,
    /// References with the SystemV convention to functions a `try_call` calls (terminator.rs).
    try_refs: FxHashMap<FuncId, ir::FuncRef>,
    /// In a `velt dev` version's initializer of a module-level value: what its end puts back.
    noting: Option<Started>,
}

/// The shadow stack slots that debug info reads described scalar locals from, and the fields of
/// structs kept in registers: a slot, and the offset in it.
#[derive(Default)]
struct Shadows {
    by_local: FxHashMap<u32, (ir::StackSlot, i32)>,
    by_var: FxHashMap<usize, (ir::StackSlot, i32)>,
    /// Per described pointer that only names a place (`Storage::Pointer`): its own slot, and
    /// where it points, the slot of the struct and the offset.
    pointers: FxHashMap<u32, (ir::StackSlot, ir::StackSlot, i32)>,
}

/// The outcome of [`translate_function`].
pub(crate) enum Translation {
    /// The source locations the instructions carry (Cranelift `SourceLoc` *n* is entry *n*;
    /// empty without debug info).
    Done(Vec<SrcLoc>),
    /// The function calls this C library function, which the module must declare first.
    NeedsLib(LibFunction),
}

/// Translate `function` into `func` (whose signature and name are already set).
pub(crate) fn translate_function(
    module: &Target,
    program: &vir::Program,
    decls: &Declarations,
    function: &vir::Function,
    func: &mut ir::Function,
    builder_ctx: &mut FunctionBuilderContext,
) -> CodegenResult<Translation> {
    check_shape(function)?;
    let mut in_memory = memory_locals(function)?;
    let split = fields::split(program, function);
    for (memory, fields) in in_memory.iter_mut().zip(&split.fields) {
        *memory &= fields.is_none();
    }
    let mut single = single_assignments(function, &in_memory);
    single.extend(&split.once);
    let (signature, name) = (func.signature.clone(), func.name.clone());
    loop {
        let attempt = velt_vir::noting(
            func,
            |func| {
                translate_once(
                    module,
                    program,
                    decls,
                    function,
                    func,
                    builder_ctx,
                    &in_memory,
                    &split,
                    &single,
                )
            },
            |_| velt_vir::working_on("compiling", function),
        )
        .inspect_err(|_| {
            // An error half-way (a float variadic argument on SysV x86-64, variadic.rs) leaves
            // the builder's context dirty: the next function on this thread must not see it.
            *builder_ctx = FunctionBuilderContext::new();
        })?;
        let (demote, srclocs) = match attempt {
            Ok(done) => done,
            Err(lib) => {
                // The builder stopped half-way: its context is not reusable as it is.
                *builder_ctx = FunctionBuilderContext::new();
                return Ok(Translation::NeedsLib(lib));
            }
        };
        if demote.is_empty() {
            return Ok(Translation::Done(srclocs));
        }
        for local in demote {
            single[local as usize] = false;
        }
        func.clear();
        func.signature = signature.clone();
        func.name = name.clone();
    }
}

/// The single-assignment locals to translate again as variables, and the source locations.
type Attempt = (Vec<u32>, Vec<SrcLoc>);

/// One translation attempt; returns the single-assignment locals that must become variables
/// (then `func` holds a finished but meaningless body), and the source location table; or the
/// C library function it needs declared.
#[allow(clippy::too_many_arguments)]
fn translate_once(
    module: &Target,
    program: &vir::Program,
    decls: &Declarations,
    function: &vir::Function,
    func: &mut ir::Function,
    builder_ctx: &mut FunctionBuilderContext,
    in_memory: &[bool],
    split: &fields::Split,
    single: &[bool],
) -> CodegenResult<Result<Attempt, LibFunction>> {
    let frontend_config = module.target_config();
    let triple = module.isa().triple();
    let far_addresses = matches!(triple.architecture, Architecture::Aarch64(_))
        && triple.binary_format == BinaryFormat::Coff;
    let rounding_instructions = rounding::has_rounding_instructions(module.isa());
    let byte_shuffles = simd::has_byte_shuffles(module.isa());
    let mut builder = FunctionBuilder::new(func, builder_ctx);
    let describe = crate::debug_info::describes_variables(triple);
    let (storage, fields, shadows) = allocate_locals(
        &mut builder,
        program,
        function,
        in_memory,
        split,
        single,
        describe,
    )?;
    let mut translator = Translator {
        module,
        program,
        decls,
        needs: None,
        function,
        builder,
        frontend_config,
        blocks: Vec::new(),
        values: vec![None; single.len()],
        storage,
        fields,
        demote: Vec::new(),
        func_refs: FxHashMap::default(),
        addr_refs: FxHashMap::default(),
        data_refs: FxHashMap::default(),
        far_addresses,
        rounding_instructions,
        byte_shuffles,
        srclocs: Vec::new(),
        srcloc_ids: FxHashMap::default(),
        shadows,
        exn: None,
        landings: FxHashMap::default(),
        try_refs: FxHashMap::default(),
        noting: None,
    };
    if let Err(e) = translator.run() {
        // Not an error of the function: the module declares the function and translates again.
        if let Some(lib) = translator.needs {
            return Ok(Err(lib));
        }
        return Err(e);
    }
    translator.builder.seal_all_blocks();
    translator.builder.finalize();
    let mut demote = translator.demote;
    demote.sort_unstable();
    demote.dedup();
    Ok(Ok((demote, translator.srclocs)))
}

fn check_shape(function: &vir::Function) -> CodegenResult<()> {
    if function.blocks.is_empty() {
        bail!("function has no blocks");
    }
    if function.locals.len() < function.params.len() {
        bail!("fewer locals than parameters");
    }
    for (i, &param) in function.params.iter().enumerate() {
        let local = function.locals[i].ty;
        if local != param {
            bail!("local _{i} has type {local:?} but parameter {i} is {param:?}");
        }
    }
    Ok(())
}

/// Which locals must live in memory: aggregates, and scalars whose address is taken
/// (an `AddrOf` place that does not start by dereferencing the local).
fn memory_locals(function: &vir::Function) -> CodegenResult<Vec<bool>> {
    let mut in_memory: Vec<bool> = function
        .locals
        .iter()
        .map(|l| matches!(l.ty, Ty::Agg(_)))
        .collect();
    let addr_of = function
        .blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .filter_map(|s| match s {
            Stmt::Assign(_, Rvalue::AddrOf(p)) => Some(p),
            _ => None,
        });
    for place in addr_of {
        if matches!(place.proj.first(), Some(Proj::Deref(_))) {
            continue;
        }
        match in_memory.get_mut(place.local.0 as usize) {
            Some(m) => *m = true,
            None => bail!("AddrOf of unknown local _{}", place.local.0),
        }
    }
    Ok(in_memory)
}

/// Which locals are assigned exactly once (parameters count their entry assignment): direct
/// assignments of the whole local and call results. Only meaningful for register locals.
fn single_assignments(function: &vir::Function, in_memory: &[bool]) -> Vec<bool> {
    let mut writes = vec![0u32; function.locals.len()];
    for w in writes.iter_mut().take(function.params.len()) {
        *w = 1;
    }
    let mut count = |p: &Place| {
        if p.proj.is_empty() {
            if let Some(w) = writes.get_mut(p.local.0 as usize) {
                *w += 1;
            }
        }
    };
    for block in &function.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(p, _) = s {
                count(p);
            }
        }
        if let Terminator::Call {
            dest: Some(dest), ..
        } = &block.term
        {
            count(dest);
        }
    }
    writes
        .iter()
        .zip(in_memory)
        .map(|(&w, &mem)| w == 1 && !mem)
        .collect()
}

/// The most bytes the memory locals of a function take: what Cranelift's signed 32-bit frame
/// offsets reach, with room for its spills and the frame around them.
const MAX_FRAME_BYTES: u64 = (1 << 31) - (1 << 24);

fn allocate_locals(
    builder: &mut FunctionBuilder,
    program: &vir::Program,
    function: &vir::Function,
    in_memory: &[bool],
    split: &fields::Split,
    single: &[bool],
    describe: bool,
) -> CodegenResult<(Vec<Storage>, Vec<fields::FieldStorage>, Shadows)> {
    let mut storage = Vec::with_capacity(function.locals.len());
    let mut fields = vec![];
    let mut shadows = Shadows::default();
    let keyed_slot = |builder: &mut FunctionBuilder, i: usize, ty: Ty| {
        let (size, align) = size_align(program, ty)?;
        Ok::<_, String>(builder.create_sized_stack_slot(StackSlotData::new_with_key(
            StackSlotKind::ExplicitSlot,
            size.max(1),
            align.trailing_zeros() as u8,
            StackSlotKey::new(i as u64),
        )))
    };
    // Memory locals: debug info finds a described local's slot by its key; the others share
    // slots where their live ranges allow (`slots`).
    let keyed = |i: usize| describe && function.locals[i].debug.is_some();
    let plan = slots::plan(program, function, in_memory, &keyed)?;
    // Cranelift's frame offsets are 32-bit, and past them it panics.
    let frame: u64 = (plan.slots.iter())
        .map(|s| u64::from(s.size) + u64::from(s.align))
        .sum();
    if frame > MAX_FRAME_BYTES {
        bail!("its values take {frame} bytes on the stack, and the most is {MAX_FRAME_BYTES}: hold large parts in arrays or in class instances");
    }
    let memory_slots: Vec<(ir::StackSlot, u32)> = plan
        .slots
        .iter()
        .map(|s| {
            // Aligned above what a slot gets: room to round the address up (`Storage::Slot`).
            let (size, align, over) = match s.align > SLOT_ALIGN_MAX {
                true => (s.size + s.align - SLOT_ALIGN_MAX, SLOT_ALIGN_MAX, s.align),
                false => (s.size, s.align, 0),
            };
            // Debug info would point at the slot's start, not at the rounded-up value: such a
            // local goes undescribed rather than shown wrong.
            let data = match s.key.filter(|_| over == 0) {
                Some(key) => StackSlotData::new_with_key(
                    StackSlotKind::ExplicitSlot,
                    size,
                    align.trailing_zeros() as u8,
                    StackSlotKey::new(u64::from(key)),
                ),
                None => StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    size,
                    align.trailing_zeros() as u8,
                ),
            };
            (builder.create_sized_stack_slot(data), over)
        })
        .collect();
    let pointer = |i: usize| split.pointers.get(i).copied().flatten();
    // The structs in registers that debug info finds in memory: described ones, and those a
    // described pointer points to.
    let mut shown = vec![false; split.fields.len()];
    if describe {
        for (i, local) in function.locals.iter().enumerate() {
            if local.debug.is_some() && !shown.is_empty() {
                shown[pointer(i).map_or(i, |(to, _)| to.0 as usize)] = true;
            }
        }
    }
    let mut struct_slots = FxHashMap::default();
    let mut next = function.locals.len();
    for (i, local) in function.locals.iter().enumerate() {
        let shadow = describe && local.debug.is_some();
        if let Some(Some(split)) = split.fields.get(i) {
            let slot = match shown[i] {
                true => Some(keyed_slot(builder, i, local.ty)?),
                false => None,
            };
            struct_slots.extend(slot.map(|s| (i as u32, s)));
            let mut at = [Storage::Unit; fields::MAX_FIELDS];
            for (storage, &(offset, ty)) in at.iter_mut().zip(split.as_slice()) {
                let shadow = slot.map(|s| (s, offset as i32));
                *storage = if single[next] {
                    (shadows.by_local).extend(shadow.map(|s| (next as u32, s)));
                    Storage::Value(next as u32)
                } else {
                    let var = builder.declare_var(scalar_type(ty));
                    shadows.by_var.extend(shadow.map(|s| (var.index(), s)));
                    Storage::Var(var)
                };
                next += 1;
            }
            storage.push(Storage::Fields(fields.len() as u32));
            fields.push(fields::FieldStorage { fields: *split, at });
            continue;
        }
        if let Some((to, offset)) = pointer(i) {
            storage.push(Storage::Pointer(to, offset));
            continue;
        }
        storage.push(match local.ty {
            Ty::Unit => Storage::Unit,
            _ if in_memory[i] => match plan.local_slot[i] {
                Some(s) => {
                    let (slot, over) = memory_slots[s as usize];
                    Storage::Slot(slot, over)
                }
                None => bail!("ICE: memory local _{i} has no planned slot"),
            },
            ty if single[i] => {
                if shadow {
                    shadows
                        .by_local
                        .insert(i as u32, (keyed_slot(builder, i, ty)?, 0));
                }
                Storage::Value(i as u32)
            }
            ty => {
                let var = builder.declare_var(scalar_type(ty));
                if shadow {
                    shadows
                        .by_var
                        .insert(var.index(), (keyed_slot(builder, i, ty)?, 0));
                }
                Storage::Var(var)
            }
        });
    }
    for (i, local) in function.locals.iter().enumerate() {
        let Some((to, offset)) = pointer(i).filter(|_| describe && local.debug.is_some()) else {
            continue;
        };
        if let Some(&slot) = struct_slots.get(&to.0) {
            let own = keyed_slot(builder, i, local.ty)?;
            (shadows.pointers).insert(i as u32, (own, slot, offset as i32));
        }
    }
    Ok((storage, fields, shadows))
}

impl<'p> Translator<'p, '_> {
    fn run(&mut self) -> CodegenResult<()> {
        // A separate entry block: VIR block 0 may be a loop header, and Cranelift's entry
        // block cannot have predecessors.
        let entry = self.builder.create_block();
        self.builder.append_block_params_for_function_params(entry);
        self.blocks = (0..self.function.blocks.len())
            .map(|_| self.builder.create_block())
            .collect();
        self.builder.switch_to_block(entry);
        // Storing the params has no location, so the function's body (its first located code,
        // where debuggers stop) starts with them stored.
        self.set_location(None);
        let params = self.builder.block_params(entry).to_vec();
        for (i, value) in params.into_iter().enumerate() {
            let loc = self.place(&Place::local(vir::Local(i as u32)))?;
            self.write(loc, Val::Scalar(value))?;
        }
        if let Some(notes) = self.notes() {
            let params = self.builder.block_params(entry).to_vec();
            self.noting = notes.start(&mut self.builder, &self.function.symbol, &params);
        }
        let first = self.blocks[0];
        self.builder.ins().jump(first, &[]);

        let function = self.function;
        for (bi, block) in function.blocks.iter().enumerate() {
            self.builder.switch_to_block(self.blocks[bi]);
            for (si, s) in block.stmts.iter().enumerate() {
                self.set_location(function.loc(bi, si));
                self.stmt(s)
                    .map_err(|e| format!("bb{bi} stmt {si} ({s:?}): {e}"))?;
            }
            self.set_location(function.term_loc(bi));
            self.terminator(&block.term)
                .map_err(|e| format!("bb{bi} terminator ({:?}): {e}", block.term))?;
        }
        Ok(())
    }

    /// How a `velt dev` version's code notes what an initializer reads.
    fn notes(&self) -> Option<NoteIn<'p>> {
        let code = self.decls.notes.as_ref()?;
        Some(NoteIn {
            code,
            call_conv: self.decls.call_conv,
        })
    }

    /// Tag the instructions that follow with `at` (debug info; a no-op without locations).
    fn set_location(&mut self, at: Option<SrcLoc>) {
        if self.program.files.is_empty() {
            return;
        }
        let loc = match at {
            Some(at) => {
                let next = self.srclocs.len() as u32;
                let id = *self.srcloc_ids.entry(at).or_insert(next);
                if id == next {
                    self.srclocs.push(at);
                }
                ir::SourceLoc::new(id)
            }
            None => ir::SourceLoc::default(),
        };
        self.builder.set_srcloc(loc);
    }

    fn block(&self, id: BlockId) -> CodegenResult<ir::Block> {
        match self.blocks.get(id.0 as usize) {
            Some(b) => Ok(*b),
            None => bail!("unknown block bb{}", id.0),
        }
    }
}
