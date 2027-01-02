//! Translation of one VIR function into an LLVM IR `define`.
//!
//! Every non-unit local gets an `alloca` in the entry block and is accessed with plain
//! loads/stores: LLVM's `mem2reg`/SROA promote the scalar ones to SSA registers and split
//! aggregates, so this is both the simplest correct mapping and fully optimizable. Params are
//! stored into their locals on entry. Submodules handle one concern each on the shared
//! `Emitter`.

mod atomic;
mod tls;
mod wasm;
pub(crate) use tls::{every, thread_blocks, tls_globals};
mod cast;
mod funclets;
mod growth;
mod lanes;
mod lifetimes;
mod loop_exits;
mod ops;
mod place;
mod stmt;
mod stop_unwind;
mod terminator;
mod value;

use std::fmt::Write;

use velt_vir::vir::{self, Ty};

use crate::debug::{DebugInfo, FnDebug};
use crate::inlining::Caps;
use crate::module::{
    allocator_group, define_prefix, definition_params, Definition, Intrinsics, FN_ATTRS,
    STOP_UNWIND_ATTRS,
};
use crate::statics::StaticNames;
use crate::target::Target;
use crate::tbaa::Access;
use crate::types::{global_name, scalar_type, size_align};
use crate::CodegenResult;

/// A resolved place: memory at `base + offset` holding a value of type `ty`.
#[derive(Clone, Debug)]
enum Loc {
    Mem {
        /// SSA name (or global) of the base pointer.
        base: String,
        offset: u64,
        /// Alignment known for `base`.
        base_align: u32,
        ty: Ty,
        /// The local whose alloca this is, when no pointer was dereferenced on the way (two
        /// places with different roots cannot overlap).
        root: Option<u32>,
        /// The alias tag of a scalar read or written here (tbaa.rs).
        tbaa: Option<Access>,
    },
    Unit,
}

impl Loc {
    fn ty(&self) -> Ty {
        match self {
            Loc::Mem { ty, .. } => *ty,
            Loc::Unit => Ty::Unit,
        }
    }

    fn tbaa(&self) -> Option<Access> {
        match self {
            Loc::Mem { tbaa, .. } => *tbaa,
            Loc::Unit => None,
        }
    }
}

/// A computed value.
#[derive(Clone, Debug)]
enum Val {
    /// SSA value or constant of a scalar type.
    Scalar(String),
    /// An aggregate in memory (copying it means memcpy/memmove).
    Agg(Loc),
    Unit,
}

/// Per-function translation state.
struct Emitter<'a> {
    program: &'a vir::Program,
    /// The names of the program's statics (`crate::statics::static_names`).
    static_names: &'a StaticNames,
    function: &'a vir::Function,
    intrinsics: &'a mut Intrinsics,
    /// Instructions emitted so far (labels included).
    body: String,
    next_temp: u32,
    /// Debug metadata of the module and this function (programs with source locations).
    debug: Option<(&'a mut DebugInfo, FnDebug)>,
    /// `, !dbg !N` appended to every instruction (empty without debug info).
    dbg_suffix: String,
    /// `Ptr` values occupy 8-byte `i64` slots in memory although machine pointers are
    /// narrower (`Target::wide_pointer_slots`, wasm32).
    wide_pointer_slots: bool,
    /// `Math.floor` & co. round through a conversion to `i64` (`Target::rounds_by_conversion`).
    rounds_by_conversion: bool,
    /// `Math.min` and `Math.max` of `f32`s are one instruction (`Target::float_minimum`).
    float_minimum: bool,
    /// What the SIMD helpers depend on of the target.
    simd: crate::simd::Arch,
    /// What the SIMD helpers may use of the target's CPUs (`Target::simd_caps`).
    simd_caps: crate::simd::Caps,
    /// The f16 conversions the target has instructions for (`Target::half_native`).
    half_native: crate::half::HalfNative,
    /// A WebAssembly program of several threads (`Target::threads`).
    threads: bool,
    /// The CPU features the code may use without checking (`Target::cpu_features`, `--cpu`).
    cpu_features: u32,
    /// The largest chunk of a lane slot in bytes (`Target::vector_bytes`).
    vector_bytes: u32,
    /// The program's array header aggregate (tbaa.rs).
    array: Option<vir::AggId>,
    /// The aggregate string bytes are read through (tbaa.rs).
    text: Option<vir::AggId>,
    /// Per aggregate: a class object's (tbaa.rs).
    objects: Vec<bool>,
    /// Per local: it only ever points into an array's data buffer (`tbaa::element_pointers`).
    element_pointers: Vec<bool>,
    /// Per local: it only ever points at a count word whose frozen mark is read
    /// (`tbaa::frozen_mark_reads`).
    frozen_mark_reads: Vec<bool>,
    /// The program uses SIMD (it declares a `velt_simd_*` extern): on WebAssembly every
    /// function then asks for the SIMD instructions, the ones without vectors too, because a
    /// vector is passed differently with and without them.
    uses_simd: bool,
    /// The blocks whose call stays a call (`noinline`: `inlining::Caps`; ascending).
    kept_calls: &'a [usize],
    /// The blocks whose call is inlined as a call-site hint (`alwaysinline`: `inlining::Caps`;
    /// ascending).
    hinted_calls: &'a [usize],
    /// The block being translated.
    block: usize,
    /// How a function C calls stops an unwind (stop_unwind.rs); `None` for the others.
    pad: Option<stop_unwind::Pad>,
    /// The `invoke`s emitted so far (stop_unwind.rs).
    invokes_made: u32,
    /// The target unwinds: calls with an unwind edge become `invoke`s (vir.rs invariant 14;
    /// design "Cleanup in unwound frames").
    unwinds: bool,
    /// The pad blocks invoked so far (each gets a landing block `%lpN`, Itanium), ascending.
    pads: std::collections::BTreeSet<u32>,
    /// On Windows x64, in a function with unwind edges: its pads' funclets (funclets.rs).
    funclets: Option<funclets::Funclets>,
    /// The funclet the block being emitted runs in (an index of `funclets`).
    funclet: Option<usize>,
    /// The float locals that live in a lane of a vector slot (`lanes`).
    slots: lanes::Slots,
    /// The integer this function returns is frozen (`loop_exits::Frozen::ret`).
    freeze_return: bool,
    /// Per block: where its large locals begin and end to matter (lifetimes.rs); empty for most.
    lifetimes: Vec<velt_vir::slots::Lifetimes>,
}

/// The code of block `bi` after its label: its statements (the lane `runs` that start in it as
/// vector code) and its terminator, the locals `frozen` at its start first.
fn emit_block(
    emitter: &mut Emitter,
    bi: usize,
    runs: &[lanes::Run],
    frozen: &[u32],
) -> CodegenResult<()> {
    let function = emitter.function;
    let block = &function.blocks[bi];
    emitter.freeze_locals(frozen)?;
    emitter.lifetimes_over(bi);
    let mut runs = runs.iter().peekable();
    let mut si = 0;
    while si < block.stmts.len() {
        // The runs that start here (several for a strided group), in order.
        let mut covered = 0;
        let ahead = (runs.clone()).take_while(|r| r.start == si).map(|r| r.len);
        let stmts = si..si + ahead.max().unwrap_or(1);
        emitter.lifetimes_begin(bi, stmts.clone());
        while let Some(run) = runs.next_if(|r| r.start == si) {
            covered = covered.max(run.len);
            emitter.set_location(function.loc(bi, si + covered - 1));
            emitter
                .lane_run(run)
                .map_err(|e| format!("bb{bi} stmts {si}..{} ({run:?}): {e}", si + covered))?;
        }
        if covered > 0 {
            emitter.lifetimes_end(bi, stmts);
            si += covered;
            continue;
        }
        let s = &block.stmts[si];
        emitter.set_location(function.loc(bi, si));
        emitter
            .stmt(s)
            .map_err(|e| format!("bb{bi} stmt {si} ({s:?}): {e}"))?;
        emitter.lifetimes_end(bi, stmts);
        si += 1;
    }
    emitter.set_location(function.term_loc(bi));
    emitter.lifetimes_begin(bi, si..si + 1);
    emitter.block = bi;
    emitter
        .terminator(&block.term)
        .map_err(|e| format!("bb{bi} terminator ({:?}): {e}", block.term))?;
    Ok(())
}

/// Translate `function` into a complete `define ... { ... }` text, appended to `out`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_function(
    out: &mut String,
    (program, static_names): (&vir::Program, &StaticNames),
    (function, index): (&vir::Function, usize),
    how: Definition,
    caps: &Caps,
    intrinsics: &mut Intrinsics,
    debug: Option<&mut DebugInfo>,
    target: &Target,
    program_features: Option<&str>,
) -> CodegenResult<()> {
    check_shape(function)?;
    // Start-up code (`vir::Function::baseline`) is emitted for the baseline CPU throughout: its
    // attributes, and every choice of instructions the emitter makes from the CPU.
    let base;
    let baseline = match function.baseline {
        true => target.baseline_attributes(),
        false => None,
    };
    let target = match baseline {
        Some(_) => {
            base = target.clone().with_cpu(Some("baseline"))?;
            &base
        }
        None => target,
    };
    let debug = debug.map(|d| {
        let f = d.function(function, how == Definition::Own);
        (d, f)
    });
    let define_dbg = debug
        .as_ref()
        .map_or(String::new(), |(_, f)| DebugInfo::define_suffix(f));
    let array = crate::tbaa::array_agg(program);
    let catching = velt_vir::eh::Catching::of_triple(&target.triple);
    let mut emitter = Emitter {
        program,
        static_names,
        function,
        intrinsics,
        body: String::new(),
        next_temp: 0,
        debug,
        dbg_suffix: String::new(),
        wide_pointer_slots: target.wide_pointer_slots(),
        rounds_by_conversion: target.rounds_by_conversion(),
        float_minimum: target.float_minimum(),
        simd: crate::simd::Arch::of(target),
        simd_caps: target.simd_caps(),
        half_native: target.half_native(),
        threads: target.threads,
        cpu_features: target.cpu_features,
        vector_bytes: target.vector_bytes(),
        array,
        text: crate::tbaa::text_agg(program),
        objects: crate::tbaa::object_aggs(program),
        element_pointers: crate::tbaa::element_pointers(program, function, array),
        frozen_mark_reads: crate::tbaa::frozen_mark_reads(function),
        uses_simd: program
            .externs
            .iter()
            .any(|e| e.symbol.starts_with("velt_simd_")),
        kept_calls: caps.kept(index),
        hinted_calls: caps.hinted(index),
        block: 0,
        pad: stop_unwind::Pad::of(function, target),
        invokes_made: 0,
        // A function C calls stops every unwind with its own pad (stop_unwind.rs), so it gets
        // no cleanup pads: they would only run before its `abort`.
        unwinds: catching.catches() && !function.stops_unwind,
        pads: Default::default(),
        funclets: None,
        funclet: None,
        slots: Default::default(),
        freeze_return: false,
        lifetimes: lifetimes::of(program, function)?,
    };
    let lanes = match target.lanes {
        true => lanes::analyze(program, function, target.vector_dots()),
        false => lanes::none(function),
    };
    emitter.slots = lanes.slots;
    if emitter.unwinds && catching == velt_vir::eh::Catching::Seh && has_unwind_edges(function) {
        emitter.funclets = Some(funclets::Funclets::of(program, function)?);
    }
    emitter.set_location(function.first_loc());
    emitter.entry_block(&lanes.poison)?;
    let frozen = loop_exits::frozen(function);
    emitter.freeze_return = frozen.ret;
    for bi in 0..function.blocks.len() {
        // With funclets, a pad's blocks follow as the funclets' own (funclets.rs).
        if (emitter.funclets.as_ref()).is_some_and(|f| !f.is_normal(bi)) {
            continue;
        }
        emitter.label(&format!("bb{bi}"));
        emit_block(&mut emitter, bi, &lanes.runs[bi], &frozen.at[bi])?;
    }
    for f in 0..emitter.funclets.as_ref().map_or(0, |f| f.count()) {
        for (bi, label) in emitter.enter_funclet(f) {
            emitter.label(&label);
            emit_block(&mut emitter, bi, &lanes.runs[bi], &frozen.at[bi])?;
        }
    }
    // At most one of them: a function C calls has only the abort pad, any other only cleanups.
    let personality = format!(
        "{}{}{}",
        emitter.finish_pad(),
        emitter.landing_blocks(),
        emitter.finish_funclets()
    );
    let ext_features;
    let features = match (emitter.uses_simd, emitter.simd) {
        _ if baseline.is_some() => baseline.unwrap_or_default(),
        (true, crate::simd::Arch::Wasm) => crate::simd::WASM_SIMD,
        (_, arch) => match extension_features(function, arch, program_features) {
            Some(f) => {
                ext_features = format!(" \"target-features\"=\"{f}\"");
                ext_features.as_str()
            }
            None => "",
        },
    };
    let attrs = match function.stops_unwind {
        true => STOP_UNWIND_ATTRS,
        false => FN_ATTRS,
    };
    // A function C calls taking or returning C structs by value: its C ABI (c_struct.rs).
    let (prefix, params) = match &function.c_abi {
        Some(c) => (
            format!(
                "{}{}",
                crate::module::define_head(function, how)?,
                crate::c_struct::definition_ret(program, function, c)?
            ),
            crate::c_struct::definition_params(function, c)?,
        ),
        None => (define_prefix(function, how)?, definition_params(function)?),
    };
    let name = global_name(&function.symbol);
    // Several objects of a link define it ([`crate::SHARED`]): COFF's linkers keep one of them
    // only from a comdat (Mach-O has none, and ELF's weak symbols do without).
    let coff = target.os == crate::target::Os::Windows;
    let comdat = match coff && how == Definition::Own && function.symbol.ends_with(crate::SHARED) {
        true => {
            let _ = writeln!(out, "${} = comdat any", name.trim_start_matches('@'));
            " comdat"
        }
        false => "",
    };
    let _ = writeln!(
        out,
        "{} {name}({}) {attrs}{}{}{}{features}{comdat}{personality}{define_dbg} {{",
        prefix,
        params,
        allocator_group(function),
        crate::module::module_export(function, target),
        inline_attrs(
            function,
            caps.too_large(index),
            !function.stops_unwind && crate::inlining::small_with_pads(function)
        ),
    );
    out.push_str(&emitter.body);
    out.push_str("}\n");
    Ok(())
}

/// The target features `function` gets for the CPU-extension operations of the program (#1330):
/// a gated function's whole set; any other function, the program's own (`program_features`).
fn extension_features(
    function: &vir::Function,
    arch: crate::simd::Arch,
    program_features: Option<&str>,
) -> Option<String> {
    let set = function.target;
    if let Some(first) = set.iter().next() {
        return crate::simd::has_ext(arch, first).then(|| set.gated_features());
    }
    program_features.map(str::to_string)
}

/// The target features every function that isn't gated gets, worked out once per module: when
/// the program uses extensions of this architecture, the extensions themselves (each one's, so a
/// program with both SHA and PCLMULQDQ gets both). LLVM uses `+sha2` / `+sha` / `+pclmul` /
/// `+aes` for nothing but those operations (each behind the runtime check), so every function may
/// have them, and an operation's helper, and the `u32x4` method around it, inline into any caller
/// (as `+simd128` does for WebAssembly programs that use vectors).
pub(crate) fn program_extension_features(
    externs: &[&vir::ExternFn],
    arch: crate::simd::Arch,
) -> Option<String> {
    use velt_vir::simd::SimdCall;
    let mut features: Vec<&str> = Vec::new();
    for e in externs {
        if let Some(SimdCall::Inst(op)) = SimdCall::of_symbol(&e.symbol) {
            let f = op.ext().op_features();
            if crate::simd::has_ext(arch, op.ext()) && !features.contains(&f) {
                features.push(f);
            }
        }
    }
    features.sort_unstable();
    (!features.is_empty()).then(|| features.join(","))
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

impl Emitter<'_> {
    /// Loop results leaving their loop: each local in `locals` (integers, their address not
    /// taken) loaded, frozen and stored back (loop_exits.rs). Each lives in its alloca: lane
    /// slots hold only floats.
    fn freeze_locals(&mut self, locals: &[u32]) -> CodegenResult<()> {
        for &l in locals {
            let ty = self.function.locals[l as usize].ty;
            let (_, align) = size_align(self.program, ty)?;
            let t = self.memory_type(ty);
            let v = self.inst(format_args!("load {t}, ptr %l{l}, align {align}"));
            let f = self.inst(format_args!("freeze {t} {v}"));
            self.line(format_args!("store {t} {f}, ptr %l{l}, align {align}"));
        }
        Ok(())
    }

    /// A separate entry block holds the allocas and spills the params: VIR block 0 may be a
    /// loop header, and LLVM's entry block cannot have predecessors.
    fn entry_block(&mut self, poison: &[lanes::Run]) -> CodegenResult<()> {
        self.label("entry");
        let function = self.function;
        self.slot_allocas();
        for (i, local) in function.locals.iter().enumerate() {
            match local.ty {
                Ty::Unit => {}
                _ if self.slots.of.get(i).copied().flatten().is_some() => {}
                Ty::Agg(_) => {
                    let (size, align) = size_align(self.program, local.ty)?;
                    self.line(format_args!(
                        "%l{i} = alloca [{} x i8], align {align}",
                        size.max(1)
                    ));
                }
                scalar => {
                    let (_, align) = size_align(self.program, scalar)?;
                    let t = self.memory_type(scalar);
                    self.line(format_args!("%l{i} = alloca {t}, align {align}"));
                }
            }
        }
        self.poison_stores(poison)?;
        for (i, &ty) in function.params.iter().enumerate() {
            if self.slots.of.get(i).copied().flatten().is_some() {
                let lane = self.place(&vir::Place::local(vir::Local(i as u32)))?;
                self.write(lane, Val::Scalar(format!("%p{i}")))?;
                continue;
            }
            let (_, align) = size_align(self.program, ty)?;
            let v = self.widen_for_store(&format!("%p{i}"), ty);
            let t = self.memory_type(ty);
            self.line(format_args!("store {t} {v}, ptr %l{i}, align {align}"));
        }
        if self.unwinds && self.funclets.is_none() && has_unwind_edges(function) {
            // Where a landing block keeps the exception for `velt_eh_resume`.
            self.line("%velt.exn = alloca ptr, align 8");
        }
        self.line("br label %bb0");
        Ok(())
    }

    /// The landing blocks of the pads invoked (`%lpN`: the exception into the function's slot,
    /// then the VIR pad, which other pads may also jump to), and the `personality` clause the
    /// function then needs (empty without them).
    fn landing_blocks(&mut self) -> &'static str {
        if self.pads.is_empty() {
            return "";
        }
        self.set_location(None);
        for pad in std::mem::take(&mut self.pads) {
            self.label(&format!("lp{pad}"));
            let lp = self.inst("landingpad { ptr, i32 } cleanup");
            let e = self.inst(format_args!("extractvalue {{ ptr, i32 }} {lp}, 0"));
            self.line(format_args!("store ptr {e}, ptr %velt.exn, align 8"));
            self.line(format_args!("br label %bb{pad}"));
        }
        " personality ptr @velt_eh_personality"
    }

    /// The LLVM type a scalar of type `ty` has in memory.
    fn memory_type(&self, ty: Ty) -> &'static str {
        if self.wide_pointer_slots && ty == Ty::Ptr {
            "i64"
        } else {
            scalar_type(ty)
        }
    }

    /// Convert a register value of type `ty` to its [`Self::memory_type`] for a store.
    fn widen_for_store(&mut self, v: &str, ty: Ty) -> String {
        if self.wide_pointer_slots && ty == Ty::Ptr {
            self.inst(format_args!("ptrtoint ptr {v} to i64"))
        } else {
            v.to_string()
        }
    }

    /// Convert a loaded value of [`Self::memory_type`] back to a register value of type `ty`.
    fn narrow_after_load(&mut self, v: String, ty: Ty) -> String {
        if self.wide_pointer_slots && ty == Ty::Ptr {
            self.inst(format_args!("inttoptr i64 {v} to ptr"))
        } else {
            v
        }
    }

    /// Attach `at` (line 0 when unknown) to the instructions emitted from now on.
    fn set_location(&mut self, at: Option<vir::SrcLoc>) {
        if let Some((d, f)) = &mut self.debug {
            let id = d.location(f, at);
            self.dbg_suffix = format!(", !dbg !{id}");
        }
    }

    fn label(&mut self, name: &str) {
        let _ = writeln!(self.body, "{name}:");
    }

    /// Emit one instruction without a result. `text` is written straight into the body (pass
    /// `format_args!`, not a `format!`ed string).
    fn line(&mut self, text: impl std::fmt::Display) {
        self.body.push_str("  ");
        let start = self.body.len();
        let _ = write!(self.body, "{text}");
        self.name_funclet(start);
        self.end_line();
    }

    /// Emit `%tN = <text>` and return `%tN`.
    fn inst(&mut self, text: impl std::fmt::Display) -> String {
        let name = numbered("%t", self.next_temp as u64);
        self.next_temp += 1;
        self.body.push_str("  ");
        self.body.push_str(&name);
        self.body.push_str(" = ");
        let start = self.body.len();
        let _ = write!(self.body, "{text}");
        self.name_funclet(start);
        self.end_line();
        name
    }

    /// The current location and the end of an instruction's line.
    fn end_line(&mut self) {
        self.body.push_str(&self.dbg_suffix);
        self.body.push('\n');
    }

    fn block(&self, id: vir::BlockId) -> CodegenResult<String> {
        if (id.0 as usize) < self.function.blocks.len() {
            // In a funclet, a jump to another one, or to the pads' end, leaves it (funclets.rs).
            if let Some(hop) = (self.funclets.as_ref()).and_then(|f| f.target(self.funclet, id.0)) {
                return Ok(hop);
            }
            Ok(numbered("%bb", u64::from(id.0)))
        } else {
            bail!("unknown block bb{}", id.0)
        }
    }
}

/// `prefix` followed by `n` in decimal (`%t12`), without the formatting machinery: every
/// instruction and place names one.
fn numbered(prefix: &str, n: u64) -> String {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    let mut n = n;
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let mut s = String::with_capacity(prefix.len() + digits.len() - at);
    s.push_str(prefix);
    // ASCII digits.
    s.extend(digits[at..].iter().map(|&d| d as char));
    s
}

/// Whether any call of `function` has an unwind edge (vir.rs invariant 14).
fn has_unwind_edges(function: &vir::Function) -> bool {
    (function.blocks.iter()).any(|b| {
        matches!(
            b.term,
            vir::Terminator::Call {
                unwind: Some(_),
                ..
            }
        )
    })
}

/// The attributes of a function no call of which returns normally (`Function::cold`, or no
/// path through it returns: a panic helper such as the out-of-bounds report): `cold`, so the
/// ways to its calls are laid out of the hot code, and `noinline`, so its body stays out of its
/// callers and they stay cheap to inline. "Never returns" stands for "its calls are rare", not
/// "its body is cold": a hot `for (;;)` worker loop that ends in `process.exit` gets these too.
/// Only its call sites are affected (without a profile LLVM does not shrink a cold body).
///
/// Otherwise std's markers (`Function::inline`): `@noInline` gives `noinline` alone (its calls
/// are not rare, so not `cold`), and `@inline` gives `alwaysinline`. A function that never
/// returns stays `cold noinline` even when marked `@inline`: the two attributes conflict, and its
/// calls are rare.
///
/// A `@cold` function (`Function::rare`) returns, but its calls are rare: `cold` alone, so the
/// ways to its calls are laid out of the hot code and LLVM inlines it only where it is tiny
/// (`noinline` too when it is `@noInline` or too large to inline).
///
/// An unmarked function that can grow too large to inline (`inlining::Caps`) gets `noinline`,
/// and one that is small but for its cleanup pads (`small_with_pads`,
/// `inlining::small_with_pads`) `inlinehint`.
fn inline_attrs(function: &vir::Function, too_large: bool, small_with_pads: bool) -> &'static str {
    let returns = (function.blocks.iter()).any(|b| matches!(b.term, vir::Terminator::Return(_)));
    if function.cold || !returns {
        return " cold noinline";
    }
    // `Function::keeps_registers` changes nothing here: LLVM ignores it, and such a function is called and
    // compiled in the platform's convention. A caller saves what it needs around the rare call alone, so a
    // loop without the call keeps its values in registers.
    if function.rare {
        // Sema keeps `@cold` and `@inline` apart.
        return match function.inline {
            vir::Inline::Never => " cold noinline",
            _ if too_large => " cold noinline",
            _ => " cold",
        };
    }
    match function.inline {
        vir::Inline::Default if too_large => " noinline",
        vir::Inline::Default if small_with_pads => " inlinehint",
        vir::Inline::Default => "",
        vir::Inline::Always => " alwaysinline",
        vir::Inline::Never => " noinline",
    }
}

#[cfg(test)]
mod numbered_tests {
    #[test]
    fn numbers_are_written_in_decimal() {
        assert_eq!(super::numbered("%t", 0), "%t0");
        assert_eq!(super::numbered("%l", 9), "%l9");
        assert_eq!(super::numbered("%bb", 10), "%bb10");
        assert_eq!(super::numbered("%t", 4096), "%t4096");
        assert_eq!(super::numbered("", u64::MAX), u64::MAX.to_string());
    }
}
