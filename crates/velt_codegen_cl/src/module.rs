//! Whole-program translation into any `cranelift_module::Module`: declares functions, externs
//! and statics (with their address relocations), then translates and defines each function.
//! Shared by the object backend and the JIT, so both exercise exactly the same code path.
//!
//! A `velt dev` version ([`Naming::Dev`]) declares references and code under different names:
//! calls and addresses go to a function's trampoline, and only the functions that changed are
//! translated (dev/).

use std::time::{Duration, Instant};

use cranelift_codegen::ir::UserFuncName;
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module, ModuleReloc};
use rustc_hash::FxHashMap;
use target_lexicon::BinaryFormat;
use velt_vir::vir;

use crate::abi::{make_signature, validate_aggregates};
use crate::cache::{compile_one, CacheStats, CodeCache};
use crate::debug_info::FunctionLines;
use crate::eh_pads;
use crate::function::{translate_function, LibFunction, Target, Translation};
use crate::parallel;
use crate::unwind::FunctionUnwind;
use crate::CodegenResult;

/// Result of `build_module`.
pub(crate) struct Built {
    /// Cranelift ids of the code of `program.funcs`, in order; `None` for functions this module
    /// does not define (dev versions).
    pub funcs: Vec<Option<FuncId>>,
    /// What references to each function resolve to (in a dev version: its trampoline, an
    /// import, or the code itself).
    pub references: Vec<FuncId>,
    /// Unwind info per defined function: SystemV CFI for ELF/Mach-O, Windows x64 for x86_64
    /// COFF (none for arm64 COFF yet).
    pub unwind: Vec<FunctionUnwind>,
    /// What `.eh_frame` names for landing pads (eh.rs), when a function has one.
    pub eh: Option<crate::eh::EhSymbols>,
    /// Line tables per defined function, when the program has source locations.
    pub lines: Vec<FunctionLines>,
    /// How many functions came from the cache.
    pub cache: CacheStats,
    /// The time of each step: declaring, translating and compiling (on every core), defining.
    pub timings: Vec<(&'static str, Duration)>,
    /// Cranelift ids of `program.statics`, in order.
    pub statics: Vec<DataId>,
}

/// Module-level ids of the program's entities, indexed by VIR id.
pub(crate) struct Declarations {
    /// What calls and address constants of each function refer to.
    pub funcs: Vec<FuncId>,
    /// `None` for a SIMD operation (`velt_vir::simd`): emitted inline, so not a symbol (an
    /// import nothing defines must not reach the linker, even unreferenced).
    pub externs: Vec<Option<FuncId>>,
    pub statics: Vec<DataId>,
    /// The thread-local data object of each `ThreadLocal` constant, by its id, where the ISA
    /// has thread-local storage (tls.rs).
    pub tls: FxHashMap<u64, DataId>,
    pub call_conv: CallConv,
    /// `velt_eh_try` and what catching needs in the object (eh.rs), with their unwind info.
    pub eh: Option<crate::eh::EhSymbols>,
    pub eh_unwind: Vec<FunctionUnwind>,
    /// Calls with an unwind edge are `try_call`s (vir.rs invariant 14): an object for a target
    /// with the Itanium unwinder (eh.rs `catches`). Then `_Unwind_Resume`, which
    /// `velt_eh_resume` calls, if the program has cleanup pads.
    pub unwinds: bool,
    pub unwind_resume: Option<FuncId>,
    /// Calls with an unwind edge are plain calls and a check (Windows x64, eh_pads.rs).
    pub seh_pads: Option<crate::eh_pads::SehPads>,
}

/// How `build_module` names and links the program's functions.
pub(crate) enum Naming<'a> {
    /// Every function is defined under its symbol with its VIR linkage (objects, tests).
    Program,
    /// A `velt dev` version: one entry per VIR function, and the statics the version imports
    /// under a symbol instead of defining them, by index (the module state's descriptor and the
    /// tables of an earlier version, dev/mod.rs).
    Dev(&'a [DevFunction], &'a FxHashMap<usize, String>),
}

/// How a `velt dev` version declares one function.
pub(crate) struct DevFunction {
    /// The name every call and address of the function resolves to: its trampoline, or (for
    /// code that is never swapped) the code itself. Imported unless this module defines it.
    pub reference: String,
    /// The reference is a trampoline this module defines from these bytes (no relocations).
    pub trampoline: Option<Vec<u8>>,
    /// This module defines the function's code under this name (equal to `reference` when the
    /// reference is the code itself).
    pub code: Option<String>,
}

/// Declare and define everything in `program` inside `module`, whose ISA is `isa`.
pub(crate) fn build_module<M: Module>(
    module: &mut M,
    isa: &dyn TargetIsa,
    program: &vir::Program,
    naming: &Naming,
) -> CodegenResult<Built> {
    build_module_cached(
        module,
        isa,
        program,
        naming,
        None,
        velt_vir::parallel::jobs(),
    )
}

/// [`build_module`], translating and compiling the functions on `jobs` threads and through
/// `cache` (see `cache`).
pub(crate) fn build_module_cached<M: Module>(
    module: &mut M,
    isa: &dyn TargetIsa,
    program: &vir::Program,
    naming: &Naming,
    cache: Option<&dyn CodeCache>,
    jobs: usize,
) -> CodegenResult<Built> {
    let start = Instant::now();
    validate_aggregates(program)?;
    let (mut decls, defs) = declare_all(module, program, naming)?;
    let target = Target::of(isa, module);
    // The code that runs before std's start-up check of the CPU (`vir::Function::baseline`):
    // translated and compiled for the baseline CPU, whatever `--cpu` says.
    let base_isa = baseline_isa(isa, program, naming)?;
    let base_target = base_isa.as_deref().map(|i| Target::of(i, module));
    let target_of = |func: &vir::Function| match (func.baseline, &base_target) {
        (true, Some(base)) => base,
        _ => &target,
    };
    let declared = start.elapsed();

    // Workers translate and compile against `target`, a copy of the declarations, while this
    // thread defines the code in the module in the functions' order: the object does not
    // depend on the number of workers or on which one compiled what.
    let start = Instant::now();
    let mut defining = Duration::ZERO;
    let mut stats = CacheStats::default();
    let mut unwind = std::mem::take(&mut decls.eh_unwind);
    let mut eh = decls.eh.clone();
    let seh = crate::eh_seh::applies(module);
    let mut stopper = None;
    let mut lines = Vec::new();
    let defined: Vec<(FuncId, &vir::Function)> = (program.funcs.iter().enumerate())
        .filter_map(|(i, func)| Some((defs[i]?, func)))
        .collect();
    let compile = |builder_ctx: &mut FunctionBuilderContext, i: usize| {
        let (id, func) = defined[i];
        compile_function(
            target_of(func),
            program,
            &decls,
            id,
            func,
            builder_ctx,
            cache,
        )
    };
    let mut own_builder_ctx = FunctionBuilderContext::new();
    let define = |i: usize, outcome: CodegenResult<Outcome>| -> CodegenResult<()> {
        let (id, func) = defined[i];
        let mut outcome = outcome?;
        // A function calling a C library function the module has not declared: declare it here
        // (in the functions' order, so its id does not depend on the workers either) and
        // compile the function again.
        while let Outcome::NeedsLib(lib) = outcome {
            if target.lib(lib).is_none() {
                let ty = lib.ty();
                let sig = make_signature(decls.call_conv, &[ty, ty], ty)?;
                let id = module
                    .declare_function(lib.name(), Linkage::Import, &sig)
                    .map_err(|e| format!("codegen: declaring `{}`: {e}", lib.name()))?;
                if let Some(base) = &base_target {
                    base.add_lib(lib, id, sig.clone());
                }
                target.add_lib(lib, id, sig);
            }
            outcome = compile(&mut own_builder_ctx, i)?;
        }
        let Outcome::Compiled(compiled) = outcome else {
            unreachable!("ICE: a function still needs a C library function");
        };
        let start = Instant::now();
        define_code(module, id, &compiled.code, &compiled.ctx.func, &func.symbol)?;
        // Its cleanup pads: an LSDA (and the personality, once).
        if let Some(code) = decls.unwinds.then_some(&compiled.code) {
            let sites = crate::eh::sites(code, false);
            if !sites.is_empty() {
                crate::eh::add_lsda(module, decls.call_conv, &mut eh, id, &sites, &mut unwind)?;
            }
        }
        defining += start.elapsed();
        stats.add(CacheStats::of(&[compiled.hit]));
        match compiled.unwind {
            // A function C calls stops a Velt panic's search on Windows x64 (eh_seh.rs).
            Some(info) if seh && func.stops_unwind => {
                unwind.push(crate::eh_seh::stop_unwind(module, &mut stopper, info)?);
            }
            // With cleanup pads on Windows x64, their handler (eh_pads.rs).
            Some(info) => {
                let (pads, code) = (decls.seh_pads, &compiled.code);
                unwind.push(eh_pads::with_pads(pads, code, info)?);
            }
            None => {}
        }
        lines.extend(compiled.lines);
        Ok(())
    };
    parallel::ordered(
        defined.len(),
        jobs,
        FunctionBuilderContext::new,
        compile,
        define,
    )?;
    let compiling = start.elapsed();
    Ok(Built {
        funcs: defs,
        statics: decls.statics,
        eh,
        references: decls.funcs,
        unwind,
        lines,
        cache: stats,
        timings: vec![
            ("declare", declared),
            ("functions", compiling),
            ("define", defining),
        ],
    })
}

/// The ISA of the start-up code (`vir::Function::baseline`): `isa`'s target and settings for the
/// baseline CPU of its architecture. `None` when the program has none, for WebAssembly, and for a
/// `velt dev` version, which runs on the machine that compiles it.
fn baseline_isa(
    isa: &dyn TargetIsa,
    program: &vir::Program,
    naming: &Naming,
) -> CodegenResult<Option<cranelift_codegen::isa::OwnedTargetIsa>> {
    use target_lexicon::Architecture;
    let arch = isa.triple().architecture;
    let native_arch = matches!(arch, Architecture::X86_64 | Architecture::Aarch64(_));
    if matches!(naming, Naming::Dev(..))
        || !native_arch
        || !program.funcs.iter().any(|f| f.baseline)
    {
        return Ok(None);
    }
    crate::isa::baseline_of(isa).map(Some)
}

/// A function translated and compiled by a worker, ready to define.
struct Compiled {
    ctx: Context,
    /// Its machine code (`cache::compile_cached` gives it rather than leaving it in `ctx`).
    code: cranelift_codegen::CompiledCode,
    /// Its code came from the cache.
    hit: bool,
    unwind: Option<FunctionUnwind>,
    lines: Option<FunctionLines>,
}

enum Outcome {
    Compiled(Box<Compiled>),
    /// It calls a C library function the module has not declared yet.
    NeedsLib(LibFunction),
}

/// Translate and compile `func` (declared as `id`), on any thread.
fn compile_function(
    target: &Target,
    program: &vir::Program,
    decls: &Declarations,
    id: FuncId,
    func: &vir::Function,
    builder_ctx: &mut FunctionBuilderContext,
    cache: Option<&dyn CodeCache>,
) -> CodegenResult<Outcome> {
    let mut ctx = Context::new();
    ctx.func.signature = crate::abi::func_signature(decls.call_conv, program, func)?;
    ctx.func.name = UserFuncName::user(0, id.as_u32());
    let translated = translate_function(target, program, decls, func, &mut ctx.func, builder_ctx)
        .map_err(|e| format!("codegen: in function `{}`: {e}", func.symbol))?;
    let srclocs = match translated {
        Translation::Done(srclocs) => srclocs,
        Translation::NeedsLib(lib) => return Ok(Outcome::NeedsLib(lib)),
    };
    let (code, hit) = match cache {
        Some(cache) => crate::cache::compile_cached(target.isa(), &mut ctx, &func.symbol, cache)?,
        None => {
            compile_one(target.isa(), &mut ctx, &func.symbol)?;
            let code = (ctx.take_compiled_code())
                .ok_or_else(|| format!("ICE: function `{}` was not compiled", func.symbol))?;
            (code, false)
        }
    };
    // A function C calls has none, so an unwind can't pass it (`Function::stops_unwind`); on
    // Windows it keeps it, as the unwinder takes a function without one for a leaf and would
    // misread the stack past it; on x64 a language handler stops a Velt panic there instead
    // (eh_seh.rs `stop_unwind`, added where the function is defined).
    let windows =
        target.isa().triple().operating_system == target_lexicon::OperatingSystem::Windows;
    let unwind = match func.stops_unwind && !windows {
        true => None,
        false => unwind_of(target.isa(), id, &code, &func.symbol)?,
    };
    let lines = match program.files.is_empty() {
        true => None,
        false => FunctionLines::new(id, func, &code, &srclocs),
    };
    Ok(Outcome::Compiled(Box::new(Compiled {
        ctx,
        code,
        hit,
        unwind,
        lines,
    })))
}

/// Declarations of everything, plus the ids of the function code this module defines.
pub(crate) fn declare_all<M: Module>(
    module: &mut M,
    program: &vir::Program,
    naming: &Naming,
) -> CodegenResult<(Declarations, Vec<Option<FuncId>>)> {
    let call_conv = module.isa().default_call_conv();
    let (funcs, defs) = match naming {
        Naming::Program => {
            let funcs = declare_program_functions(module, program, call_conv)?;
            // An imported function's code is in another object (vir.rs invariant 11).
            let defs = (funcs.iter().zip(&program.funcs))
                .map(|(&id, f)| (f.linkage != vir::Linkage::Import).then_some(id))
                .collect();
            (funcs, defs)
        }
        Naming::Dev(names, _) => declare_dev_functions(module, program, call_conv, names)?,
    };
    let mut externs = Vec::with_capacity(program.externs.len());
    let (mut tls, mut tls_keys) = (FxHashMap::default(), FxHashMap::default());
    let (mut eh, mut eh_try, mut eh_unwind) = (None, None, vec![]);
    let mut eh_catches = None;
    let (mut unwind_resume, mut has_pads) = (None, false);
    // `velt_simd_cpuid` and `velt_simd_xgetbv` on x86-64: functions this module defines (cpuid.rs).
    let mut asks: [Option<FuncId>; 2] = [None, None];
    let used = crate::externs::used(program);
    for (e, used) in program.externs.iter().zip(used) {
        let asked = velt_vir::simd::SimdCall::of_symbol(&e.symbol)
            .and_then(|call| crate::cpuid::kind(module, &call).map(|k| (k, call)));
        if let Some((is_cpuid, call)) = asked {
            let (params, ret) = call.signature();
            if e.params != params || e.ret != ret {
                bail!("ICE: `{}` declared with another signature", e.symbol);
            }
            let slot = &mut asks[usize::from(is_cpuid)];
            let id = match *slot {
                Some(id) => id,
                None => {
                    let link = crate::cpuid::LINKAGE;
                    let id = declare_function(module, call_conv, &e.symbol, &params, ret, link)?;
                    crate::cpuid::define(module, call_conv, id, is_cpuid)?;
                    *slot = Some(id);
                    id
                }
            };
            externs.push(Some(id));
            continue;
        }
        // Catching a Velt panic: a function this module defines (eh.rs).
        if velt_vir::eh::is_try(&e.symbol) {
            let id = match eh_try {
                Some(id) => id,
                None => {
                    let (p, r) = velt_vir::eh::try_signature();
                    let id = declare_function(module, call_conv, &e.symbol, &p, r, Linkage::Local)?;
                    crate::eh::define(module, call_conv, id, &mut eh, &mut eh_unwind)?;
                    eh_try = Some(id);
                    id
                }
            };
            externs.push(Some(id));
            continue;
        }
        // Continuing an unwind from a cleanup pad: emitted in place (function/terminator.rs),
        // as a call of `_Unwind_Resume` where calls unwind (of `RaiseException` on Windows x64,
        // declared after the externs: eh_pads.rs).
        if velt_vir::eh::is_resume(&e.symbol) {
            has_pads = true;
            if unwind_resume.is_none() && crate::eh::catches(module) {
                let sig = make_signature(call_conv, &[vir::Ty::Ptr], vir::Ty::Unit)?;
                let id = module
                    .declare_function("_Unwind_Resume", Linkage::Import, &sig)
                    .map_err(|e| format!("codegen: declaring `_Unwind_Resume`: {e}"))?;
                unwind_resume = Some(id);
            }
            externs.push(None);
            continue;
        }
        // Whether `velt_eh_try` catches: a constant this module defines (eh.rs).
        if velt_vir::eh::is_catches(&e.symbol) {
            let id = match eh_catches {
                Some(id) => id,
                None => {
                    let (p, r) = velt_vir::eh::catches_signature();
                    let id = declare_function(module, call_conv, &e.symbol, &p, r, Linkage::Local)?;
                    crate::eh::define_catches(module, call_conv, id, &mut eh_unwind)?;
                    eh_catches = Some(id);
                    id
                }
            };
            externs.push(Some(id));
            continue;
        }
        // A thread-local value: inline on thread-local storage, or a function this module
        // defines on the operating system's thread keys (tls.rs).
        if let Some(call) = velt_vir::tls::TlsCall::of_symbol(&e.symbol) {
            let (params, ret) = call.signature();
            if e.params != params || e.ret != ret {
                bail!("ICE: `{}` declared with another signature", e.symbol);
            }
            if crate::tls::native(module) {
                crate::tls::data(module, &mut tls, call)?;
                externs.push(None);
                continue;
            }
            // One the loaded hook library defines (its objects' values): the program calls its
            // accessor there, so both use the library's value on each thread.
            let library = matches!(naming, Naming::Dev(..))
                && crate::hook_libraries::lookup(&e.symbol).is_some();
            let linkage = if library {
                Linkage::Import
            } else {
                Linkage::Local
            };
            let id = declare_function(module, call_conv, &e.symbol, &e.params, e.ret, linkage)?;
            if library {
                externs.push(Some(id));
                continue;
            }
            let sig = make_signature(call_conv, &e.params, e.ret)?;
            // A `velt dev` version imports the session's key slot (dev/mod.rs), so every
            // version of the program uses one key per constant.
            let shared = matches!(naming, Naming::Dev(..));
            crate::tls::define_on_keys(module, call_conv, &mut tls_keys, call, id, sig, shared)?;
            externs.push(Some(id));
            continue;
        }
        // Operations emitted inline (function/simd.rs, function/atomic.rs, and the math
        // operations: `math_value`): nothing to link, so no undefined
        // symbol in the object either.
        let inline_math = velt_vir::math::MathOp::of_extern(e).is_some();
        if velt_vir::simd::SimdCall::of_symbol(&e.symbol).is_some()
            || velt_vir::atomic::AtomicCall::of_symbol(&e.symbol).is_some()
            || velt_vir::field::FieldOp::of_symbol(&e.symbol).is_some()
            || inline_math
        {
            externs.push(None);
            continue;
        }
        // An import nothing uses would be an undefined symbol, which link.exe refuses.
        if !used {
            externs.push(None);
            continue;
        }
        if e.c_abi.is_some() {
            // C structs by value (#2187 layer 3): abi.rs `c_signature`.
            let sig = crate::abi::c_signature(call_conv, program, e)?;
            let id = module
                .declare_function(&e.symbol, Linkage::Import, &sig)
                .map_err(|err| format!("codegen: declaring function `{}`: {err}", e.symbol))?;
            externs.push(Some(id));
            continue;
        }
        externs.push(Some(declare_function(
            module,
            call_conv,
            &e.symbol,
            &e.params,
            e.ret,
            Linkage::Import,
        )?));
    }
    let seh_pads = crate::eh_pads::declare(module, call_conv, has_pads, &mut eh_unwind)?;
    let mut statics = Vec::with_capacity(program.statics.len());
    for (i, s) in program.statics.iter().enumerate() {
        // A static atomic's word, in a `velt dev` version: the session's (dev/mod.rs), so
        // every version changes the same one.
        let declared = match (s.mutable, naming, &s.symbol) {
            // An earlier version's copy, which this one uses instead of its own.
            (_, Naming::Dev(_, shared), _) if shared.contains_key(&i) => {
                module.declare_data(&shared[&i], Linkage::Import, false, false)
            }
            (Some(id), Naming::Dev(..), _) => {
                let sym = velt_vir::atomic::static_symbol(id);
                module.declare_data(&sym, Linkage::Import, true, false)
            }
            // A named static (vir invariant 13): the link's one copy, under its symbol.
            (mutable, _, Some(sym)) => {
                let linkage = match s.linkage {
                    vir::Linkage::Import => Linkage::Import,
                    _ => Linkage::Hidden,
                };
                // A C variable (vir `StaticData::c_global`): the program writes it too.
                module.declare_data(sym, linkage, mutable.is_some() || s.c_global, false)
            }
            (mutable, _, None) => module.declare_anonymous_data(mutable.is_some(), false),
        };
        statics.push(declared.map_err(|e| format!("codegen: declaring static #{i}: {e}"))?);
    }
    let targets = RelocTargets {
        funcs: &funcs,
        externs: &externs,
        statics: &statics,
    };
    // Defined after all declarations: relocations may point at any function, extern or static.
    for (i, s) in program.statics.iter().enumerate() {
        let dev_word = s.mutable.is_some() && matches!(naming, Naming::Dev(..));
        let shared = matches!(naming, Naming::Dev(_, shared) if shared.contains_key(&i));
        if !dev_word && !shared && s.linkage != vir::Linkage::Import {
            define_static(module, &targets, i, s)?;
        }
    }
    let decls = Declarations {
        funcs,
        externs,
        statics,
        tls,
        call_conv,
        eh,
        eh_unwind,
        unwinds: crate::eh::catches(module),
        unwind_resume,
        seh_pads,
    };
    Ok((decls, defs))
}

/// Every function under its symbol, with its VIR linkage (an imported one as an import).
fn declare_program_functions<M: Module>(
    module: &mut M,
    program: &vir::Program,
    call_conv: CallConv,
) -> CodegenResult<Vec<FuncId>> {
    let internal = internal_linkage(module, program);
    let mut funcs = Vec::with_capacity(program.funcs.len());
    for f in &program.funcs {
        let linkage = match f.linkage {
            vir::Linkage::Export => Linkage::Export,
            vir::Linkage::Internal => internal,
            vir::Linkage::Import => Linkage::Import,
        };
        // A function C calls with C structs by value has its C signature (abi.rs).
        let sig = crate::abi::func_signature(call_conv, program, f)
            .map_err(|e| format!("codegen: function `{}`: {e}", f.symbol))?;
        let id = (module.declare_function(&f.symbol, linkage, &sig))
            .map_err(|e| format!("codegen: declaring function `{}`: {e}", f.symbol))?;
        funcs.push(id);
    }
    Ok(funcs)
}

/// A dev version's functions: (reference ids, code ids). Trampolines are defined right away.
fn declare_dev_functions<M: Module>(
    module: &mut M,
    program: &vir::Program,
    call_conv: CallConv,
    names: &[DevFunction],
) -> CodegenResult<(Vec<FuncId>, Vec<Option<FuncId>>)> {
    if names.len() != program.funcs.len() {
        bail!(
            "ICE: dev naming for {} of {} functions",
            names.len(),
            program.funcs.len()
        );
    }
    let mut refs = Vec::with_capacity(names.len());
    let mut defs = Vec::with_capacity(names.len());
    for (f, name) in program.funcs.iter().zip(names) {
        let code_is_reference = name.code.as_ref() == Some(&name.reference);
        let linkage = if name.trampoline.is_some() || code_is_reference {
            Linkage::Local
        } else {
            Linkage::Import
        };
        let sym = &name.reference;
        // A function C calls with C structs by value has its C signature (abi.rs).
        let sig = crate::abi::func_signature(call_conv, program, f)
            .map_err(|e| format!("codegen: function `{sym}`: {e}"))?;
        let declare = |module: &mut M, sym: &str, linkage| {
            module
                .declare_function(sym, linkage, &sig)
                .map_err(|e| format!("codegen: declaring function `{sym}`: {e}"))
        };
        let reference = declare(module, sym, linkage)?;
        if let Some(bytes) = &name.trampoline {
            module
                .define_function_bytes(reference, 16, bytes, &[])
                .map_err(|e| format!("codegen: trampoline `{sym}`: {e}"))?;
        }
        let code = match &name.code {
            Some(_) if code_is_reference => Some(reference),
            Some(code) => Some(declare(module, code, Linkage::Local)?),
            None => None,
        };
        refs.push(reference);
        defs.push(code);
    }
    Ok((refs, defs))
}

/// Linkage of `Linkage::Internal` functions. With debug info wanted (the VIR carries source
/// locations) on COFF they become external symbols: `link /DEBUG` only puts external symbols
/// into the PDB, and without them debuggers and profilers attribute every Velt function to the
/// nearest public one. ELF and Mach-O keep local symbols in their symbol tables anyway.
fn internal_linkage<M: Module>(module: &M, program: &vir::Program) -> Linkage {
    let coff = module.isa().triple().binary_format == BinaryFormat::Coff;
    if coff && !program.files.is_empty() {
        Linkage::Export
    } else {
        Linkage::Local
    }
}

fn declare_function<M: Module>(
    module: &mut M,
    call_conv: CallConv,
    symbol: &str,
    params: &[vir::Ty],
    ret: vir::Ty,
    linkage: Linkage,
) -> CodegenResult<FuncId> {
    let sig = make_signature(call_conv, params, ret)
        .map_err(|e| format!("codegen: function `{symbol}`: {e}"))?;
    module
        .declare_function(symbol, linkage, &sig)
        .map_err(|e| format!("codegen: declaring function `{symbol}`: {e}"))
}

/// Module ids that static relocations may refer to.
struct RelocTargets<'a> {
    funcs: &'a [FuncId],
    externs: &'a [Option<FuncId>],
    statics: &'a [DataId],
}

/// Statics are anonymous data objects (no symbol clashes with user code), read-only except
/// static atomics' words. Relocated
/// slots become absolute 8-byte address relocations (Abs8 / ADDR64) against their targets.
fn define_static<M: Module>(
    module: &mut M,
    targets: &RelocTargets,
    index: usize,
    data: &vir::StaticData,
) -> CodegenResult<()> {
    let align = data.align.max(1);
    if !align.is_power_of_two() {
        bail!(
            "codegen: static #{index}: alignment {} is not a power of two",
            data.align
        );
    }
    // Zero-sized data objects are awkward in some object formats; pad to one byte.
    let bytes = if data.bytes.is_empty() {
        vec![0u8]
    } else {
        data.bytes.clone()
    };
    let mut desc = DataDescription::new();
    desc.define(bytes.into_boxed_slice());
    desc.set_align(u64::from(align));
    for (offset, target) in &data.relocs {
        if u64::from(*offset) + 8 > data.bytes.len() as u64 {
            bail!("codegen: static #{index}: relocation at {offset} is out of bounds");
        }
        write_reloc(module, targets, &mut desc, *offset, target)
            .map_err(|e| format!("codegen: static #{index}: relocation at {offset}: {e}"))?;
    }
    module
        .define_data(targets.statics[index], &desc)
        .map_err(|e| format!("codegen: defining static #{index}: {e}"))?;
    Ok(())
}

fn write_reloc<M: Module>(
    module: &mut M,
    targets: &RelocTargets,
    desc: &mut DataDescription,
    offset: u32,
    target: &vir::Const,
) -> CodegenResult<()> {
    let lookup = |ids: &[FuncId], id: u32, what: &str| {
        ids.get(id as usize)
            .copied()
            .ok_or_else(|| format!("unknown {what} #{id}"))
    };
    match target {
        vir::Const::Func(f) => {
            let func = module.declare_func_in_data(lookup(targets.funcs, f.0, "function")?, desc);
            desc.write_function_addr(offset, func);
        }
        vir::Const::Extern(e) => {
            let id = match targets.externs.get(e.0 as usize) {
                Some(Some(id)) => *id,
                Some(None) => bail!(
                    "the address of inline operation #{} (SIMD, atomic or `velt_math_*`) is taken",
                    e.0
                ),
                None => bail!("unknown extern #{}", e.0),
            };
            let func = module.declare_func_in_data(id, desc);
            desc.write_function_addr(offset, func);
        }
        vir::Const::Static(s) => {
            let data = targets
                .statics
                .get(s.0 as usize)
                .copied()
                .ok_or_else(|| format!("unknown static #{}", s.0))?;
            let gv = module.declare_data_in_data(data, desc);
            desc.write_data_addr(offset, gv, 0);
        }
        other => bail!("target {other} is not an address"),
    }
    Ok(())
}

/// Compile `ctx`'s function and define it as `id` in `module`.
pub(crate) fn define<M: Module>(
    module: &mut M,
    id: FuncId,
    ctx: &mut Context,
    symbol: &str,
) -> CodegenResult<()> {
    compile_one(module.isa(), ctx, symbol)?;
    define_compiled(module, id, ctx, symbol)
}

/// Define `id` in `module` with the code compiled in `ctx`.
fn define_compiled<M: Module>(
    module: &mut M,
    id: FuncId,
    ctx: &Context,
    symbol: &str,
) -> CodegenResult<()> {
    let code = ctx
        .compiled_code()
        .ok_or_else(|| format!("ICE: function `{symbol}` was not compiled"))?;
    define_code(module, id, code, &ctx.func, symbol)
}

/// Define `id` in `module` with `code`, compiled from `func`.
fn define_code<M: Module>(
    module: &mut M,
    id: FuncId,
    code: &cranelift_codegen::CompiledCode,
    func: &cranelift_codegen::ir::Function,
    symbol: &str,
) -> CodegenResult<()> {
    let relocs: Vec<ModuleReloc> = code
        .buffer
        .relocs()
        .iter()
        .map(|reloc| ModuleReloc::from_mach_reloc(reloc, func, id))
        .collect();
    let alignment = u64::from(code.buffer.alignment);
    module
        .define_function_bytes(id, alignment, code.buffer.data(), &relocs)
        .map_err(|e| format!("codegen: defining function `{symbol}` failed: {e:?}"))
}

pub(crate) fn unwind_info(
    isa: &dyn TargetIsa,
    id: FuncId,
    ctx: &Context,
    symbol: &str,
) -> CodegenResult<Option<FunctionUnwind>> {
    let Some(code) = ctx.compiled_code() else {
        return Ok(None);
    };
    unwind_of(isa, id, code, symbol)
}

/// [`unwind_info`] of `code`.
fn unwind_of(
    isa: &dyn TargetIsa,
    id: FuncId,
    code: &cranelift_codegen::CompiledCode,
    symbol: &str,
) -> CodegenResult<Option<FunctionUnwind>> {
    let info = crate::unwind::function_unwind(code, isa)
        .map_err(|e| format!("codegen: unwind info for `{symbol}`: {e}"))?;
    Ok(info.map(|info| (id, code.code_info().total_size, info)))
}
