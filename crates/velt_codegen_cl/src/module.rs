//! Whole-program translation into any `cranelift_module::Module`: declares functions, externs
//! and statics (with their address relocations), then translates and defines each function.
//! Shared by the object backend and the JIT, so both exercise exactly the same code path.
//!
//! A `velt dev` version ([`Naming::Dev`]) declares references and code under different names:
//! calls and addresses go to a function's trampoline, and only the functions that changed are
//! translated (dev/).
//!
//! Code is translated against names of its own and gets the module's ids when it is defined
//! (ids.rs). What it reads of the declarations is worked out from the program (function/target.rs),
//! so translating a function needs nothing of the module.
//!
//! On the way to compiling functions while others are still lowered (#7066):
//! - Code names functions, externs, library functions, statics, thread-local storage and what
//!   cleanup pads use by `ids::Func` and `ids::Data`; `Ids::resolve` puts the module's ids in a
//!   function's relocations right before `define_code` (and before kept/out.rs reads them).
//! - `Target` reads the program's headers, externs and the statics' linkage only: neither the
//!   module nor another function's code.
//! - A debug build compiles each function right after its passes, before anything is declared
//!   (ready.rs); `Ready` gives the code to `build_module_cached`, which declares and defines.
//! - Left: compiling them while others are lowered, and kept code (kept/) in such a build.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use cranelift_codegen::ir::Signature;
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{DataId, FuncId, Linkage, Module};
use rustc_hash::FxHashMap;
use target_lexicon::BinaryFormat;
use velt_vir::vir;

use crate::abi::{func_signature, make_signature, validate_aggregates, Reached};
use crate::bodies::Program;
use crate::cache::{CacheStats, CodeCache};
use crate::compile::{baseline_isa, compile_function, define_code, Compiling, Outcome};
use crate::debug_info::unit::{Described, Unit};
use crate::debug_info::Types;
use crate::dev::notes::NoteCode;
use crate::eh_pads;
use crate::externs::Kind;
use crate::function::Target;
use crate::ids::Ids;
use crate::kept::{into::Giving, out::Names, Code, KeptCode};
use crate::parallel;
use crate::ready::Ready;
use crate::statics::{define_static, RelocTargets};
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
    /// The debug information of the defined functions, when the program has source locations.
    pub unit: Unit,
    /// The machine code of the functions defined, in bytes.
    pub code_bytes: usize,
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
    /// `_Unwind_Resume`, which `velt_eh_resume` calls, if the program has cleanup pads and calls
    /// unwind (function/target.rs `unwinds`).
    pub unwind_resume: Option<FuncId>,
    /// Calls with an unwind edge are plain calls and a check (Windows x64, eh_pads.rs).
    pub seh_pads: Option<crate::eh_pads::SehPads>,
}

/// What [`declare_all`] made.
pub(crate) struct Declared {
    pub decls: Declarations,
    /// The ids of the function code this module defines.
    pub defs: Vec<Option<FuncId>>,
    /// `velt_eh_try` and what catching needs in the object (eh.rs), with their unwind info.
    pub eh: Option<crate::eh::EhSymbols>,
    pub eh_unwind: Vec<FunctionUnwind>,
}

/// How `build_module` names and links the program's functions.
pub(crate) enum Naming<'a> {
    /// Every function is defined under its symbol with its VIR linkage (objects, tests).
    Program,
    /// A `velt dev` version: one entry per VIR function, and the statics the version imports
    /// under a symbol instead of defining them, by index (the module state's descriptor and the
    /// tables of an earlier version, dev/mod.rs), and how its code notes what an initializer
    /// reads (dev/notes.rs).
    Dev(
        &'a [DevFunction],
        &'a FxHashMap<usize, String>,
        &'a NoteCode,
    ),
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
#[cfg(test)]
pub(crate) fn build_module<M: Module>(
    module: &mut M,
    isa: &dyn TargetIsa,
    program: &vir::Program,
    naming: &Naming,
) -> CodegenResult<Built> {
    build_module_cached(
        module,
        isa,
        Program::Borrowed(program),
        naming,
        How {
            cache: None,
            kept: None,
            ready: None,
            used: None,
            jobs: velt_vir::parallel::jobs(),
        },
    )
}

/// Where the code of the functions of a module comes from.
pub(crate) struct How<'a> {
    /// They are compiled through this cache (see `cache`)…
    pub cache: Option<&'a dyn CodeCache>,
    /// … but for those it has, which are taken as they are (kept/)…
    pub kept: Option<&'a dyn KeptCode>,
    /// … or were compiled before (ready.rs).
    pub ready: Option<Ready>,
    /// The externs the program uses ([`crate::externs::used`]), where that is known.
    pub used: Option<Vec<bool>>,
    /// The threads to compile on.
    pub jobs: usize,
}

/// [`build_module`], with the functions' code as `how` says.
pub(crate) fn build_module_cached<M: Module>(
    module: &mut M,
    isa: &dyn TargetIsa,
    program: Program,
    naming: &Naming,
    how: How,
) -> CodegenResult<Built> {
    let How {
        cache,
        kept,
        ready,
        used,
        jobs,
    } = how;
    let start = Instant::now();
    validate_aggregates(program.get())?;
    let more = kept.map_or_else(Vec::new, |k| crate::kept::into::externs(program.get(), k));
    let Declared {
        decls,
        defs,
        mut eh,
        eh_unwind: mut unwind,
    } = {
        let program = program.get();
        let used = used.unwrap_or_else(|| match &ready {
            Some(ready) => ready.used_externs(program),
            None => crate::externs::used(program),
        });
        declare_all(module, program, naming, (used, &more))?
    };
    // What is kept, taken or given, reads the statics to the end.
    let (program, bodies) = program.split(defs.iter().map(Option::is_some), kept.is_some());
    // Code is translated with ids of its own (ids.rs), which `ids` resolves when it is defined.
    let ids = Ids {
        program,
        decls: &decls,
    };
    let target = Target::of(isa, program, naming);
    // The code that runs before std's start-up check of the CPU (`vir::Function::baseline`):
    // translated and compiled for the baseline CPU, whatever `--cpu` says.
    let base_isa = baseline_isa(isa, program, naming)?;
    let base_target = base_isa.as_deref().map(|i| Target::of(i, program, naming));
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
    let mut code_bytes = 0;
    let seh = crate::eh_seh::applies(isa);
    let mut stopper = None;
    let optimized = isa.flags().opt_level() != cranelift_codegen::settings::OptLevel::None;
    let mut described = Unit::of(program, optimized);
    let types = Types::new(program);
    let mut giving = kept.map(|k| Giving::new(program, &decls, k));
    let names = kept.map(|k| Names::new(program, &decls, k));
    let defined: Vec<(FuncId, &vir::Function, vir::FuncId)> = (program.funcs.iter().enumerate())
        .filter_map(|(i, func)| Some((defs[i]?, func, vir::FuncId(i as u32))))
        .collect();
    let with = Compiling {
        program,
        cache,
        twins: None,
        types: &types,
    };
    let compile = |builder_ctx: &mut FunctionBuilderContext, i: usize| {
        let (_, func, at) = defined[i];
        let body = bodies.take(i);
        let func = &*body.as_ref().unwrap_or(func).whole();
        let extent = kept.and_then(|k| k.extent(at));
        let compiled = compile_function(target_of(func), &with, at, extent, func, builder_ctx)?;
        Ok(Outcome::Compiled(Box::new(compiled)))
    };
    // The ids of the C library functions, each declared for the first function that calls it (in
    // the functions' order, so that they don't depend on the workers).
    let mut libs: FxHashMap<&str, FuncId> = FxHashMap::default();
    let mut define = |i: usize, outcome: CodegenResult<Outcome>| -> CodegenResult<()> {
        let (id, func, at) = defined[i];
        let outcome = outcome?;
        let start = Instant::now();
        // The code in the module, with what the object says about it.
        let (size, line);
        let (info, sites, rets, rows) = match outcome {
            Outcome::Compiled(mut compiled) => {
                ids.resolve(id, &mut compiled.code.relocs, |lib| {
                    if let Some(&id) = libs.get(lib.name()) {
                        return Ok(id);
                    }
                    let sig = lib.signature(decls.call_conv);
                    let id = module
                        .declare_function(lib.name(), Linkage::Import, &sig)
                        .map_err(|e| format!("codegen: declaring `{}`: {e}", lib.name()))?;
                    libs.insert(lib.name(), id);
                    Ok(id)
                })?;
                size = compiled.code.bytes.len() as u32;
                line = compiled.start.line;
                define_code(module, id, &compiled.code, &func.symbol)?;
                stats.add(CacheStats::of(&[compiled.hit]));
                if let (Some(kept), Some(names)) = (kept.filter(|k| k.wants(at)), &names) {
                    let declared = module.declarations();
                    kept.made(
                        at,
                        crate::kept::out::take(names, declared, func, &compiled, kept.extent(at)),
                    );
                }
                let c = *compiled;
                (
                    c.unwind.map(|(_, size, u)| (id, size, u)),
                    c.sites,
                    c.seh_rets,
                    c.lines,
                )
            }
            Outcome::Kept(code) => {
                let Some(giving) = &mut giving else {
                    unreachable!("ICE: kept code without a store");
                };
                let extent = kept.and_then(|k| k.extent(at));
                if !code.is_in_place(extent) {
                    bail!(
                        "codegen: the kept code of `{}` is from another line",
                        func.symbol
                    );
                }
                line = extent.map_or(code.line, |e| e.start.line);
                giving.define(module, id, func, code, line)?;
                size = code.bytes.len() as u32;
                let info = crate::kept::into::unwind(code)?.map(|u| (id, size, u));
                let sites = code.sites.iter().map(|&(ret_addr, pad)| crate::eh::Site {
                    ret_addr,
                    pad,
                    catch: false,
                });
                let rows = code.lines.clone().filter(|_| !program.files.is_empty());
                (info, sites.collect(), code.pad_returns.clone(), rows)
            }
        };
        // Its cleanup pads: an LSDA (and the personality, once).
        if !sites.is_empty() {
            crate::eh::add_lsda(module, decls.call_conv, &mut eh, id, &sites, &mut unwind)?;
        }
        defining += start.elapsed();
        code_bytes += size as usize;
        match info {
            // A function C calls stops a Velt panic's search on Windows x64 (eh_seh.rs).
            Some(info) if seh && func.stops_unwind => {
                unwind.push(crate::eh_seh::stop_unwind(module, &mut stopper, info)?);
            }
            // With cleanup pads on Windows x64, their handler (eh_pads.rs).
            Some(info) => unwind.push(eh_pads::with_pads(decls.seh_pads, &rets, info)?),
            None => {}
        }
        if let Some(lines) = rows {
            let function = Described {
                id,
                size,
                func: at,
                line,
            };
            described.place(function, &lines, &types)?;
        }
        Ok(())
    };
    // The kept ones are defined between those the workers compile, without going through them.
    let codes: Vec<Option<&Code>> = (defined.iter())
        .map(|&(_, _, at)| kept.and_then(|k| k.code(at)))
        .collect();
    let fresh: Vec<usize> = (0..defined.len()).filter(|&i| codes[i].is_none()).collect();
    let mut next = 0;
    let mut define_to = |end: usize, define: &mut dyn FnMut(usize, _) -> CodegenResult<()>| {
        for (i, code) in codes.iter().enumerate().take(end).skip(next) {
            if let Some(code) = code {
                define(i, Ok(Outcome::Kept(code)))?;
            }
        }
        next = end;
        CodegenResult::Ok(())
    };
    match ready {
        Some(mut ready) => {
            for &i in &fresh {
                define_to(i, &mut define)?;
                define(i, ready.take(defined[i].2).map(Outcome::Compiled))?;
            }
        }
        None => parallel::ordered(
            fresh.len(),
            jobs,
            FunctionBuilderContext::new,
            |builder_ctx, i| compile(builder_ctx, fresh[i]),
            |i, outcome| {
                define_to(fresh[i], &mut define)?;
                define(fresh[i], outcome)
            },
        )?,
    }
    define_to(defined.len(), &mut define)?;
    let compiling = start.elapsed();
    Ok(Built {
        funcs: defs,
        statics: decls.statics,
        unit: described,
        eh,
        references: decls.funcs,
        unwind,
        code_bytes,
        cache: stats,
        timings: vec![
            ("declare", declared),
            ("functions", compiling),
            ("define", defining),
        ],
    })
}

/// Declarations of everything. `used`: per extern of the program, whether anything uses it; `more`:
/// externs beyond the program's, which kept code uses.
pub(crate) fn declare_all<M: Module>(
    module: &mut M,
    program: &vir::Program,
    naming: &Naming,
    (used, more): (Vec<bool>, &[vir::ExternFn]),
) -> CodegenResult<Declared> {
    let call_conv = module.isa().default_call_conv();
    let (funcs, defs) = match naming {
        Naming::Program => {
            let funcs = declare_program_functions(module, program)?;
            // An imported function's code is in another object (vir.rs invariant 11).
            let defs = (funcs.iter().zip(&program.funcs))
                .map(|(&id, f)| (f.linkage != vir::Linkage::Import).then_some(id))
                .collect();
            (funcs, defs)
        }
        Naming::Dev(names, ..) => declare_dev_functions(module, program, names)?,
    };
    let mut externs = Vec::with_capacity(program.externs.len());
    let (mut tls, mut tls_keys) = (FxHashMap::default(), FxHashMap::default());
    let (mut eh, mut eh_try, mut eh_unwind) = (None, None, vec![]);
    let mut eh_catches = None;
    let (mut unwind_resume, mut has_pads) = (None, false);
    let mut asks: [Option<FuncId>; 2] = [None, None];
    let used = used
        .into_iter()
        .chain(std::iter::repeat_n(true, more.len()));
    for (i, (e, used)) in program.externs.iter().chain(more).zip(used).enumerate() {
        // One of the kept code's that the program has too.
        if i >= program.externs.len() && module.declarations().get_name(&e.symbol).is_some() {
            externs.push(None);
            continue;
        }
        let kind = Kind::of(module.isa(), naming, e);
        if let Kind::Cpu(_) | Kind::Storage(_) | Kind::Keys(_) = kind {
            let (params, ret) = match kind {
                Kind::Cpu(call) => call.signature(),
                Kind::Storage(call) | Kind::Keys(call) => call.signature(),
                _ => unreachable!("ICE: checked above"),
            };
            if e.params != params || e.ret != ret {
                bail!("ICE: `{}` declared with another signature", e.symbol);
            }
        }
        let declare = |module: &mut M, linkage: Linkage| {
            let sig = kind.signature(call_conv, program, e)?;
            module
                .declare_function(&e.symbol, linkage, &sig)
                .map_err(|err| format!("codegen: declaring function `{}`: {err}", e.symbol))
        };
        externs.push(match kind {
            Kind::Cpu(call) => {
                let is_cpuid = call == velt_vir::simd::SimdCall::Cpuid;
                let slot = &mut asks[usize::from(is_cpuid)];
                if slot.is_none() {
                    let id = declare(module, crate::cpuid::LINKAGE)?;
                    crate::cpuid::define(module, call_conv, id, is_cpuid)?;
                    *slot = Some(id);
                }
                *slot
            }
            Kind::Try => {
                if eh_try.is_none() {
                    let id = declare(module, Linkage::Local)?;
                    crate::eh::define(module, call_conv, id, &mut eh, &mut eh_unwind)?;
                    eh_try = Some(id);
                }
                eh_try
            }
            Kind::Catches => {
                if eh_catches.is_none() {
                    let id = declare(module, Linkage::Local)?;
                    crate::eh::define_catches(module, call_conv, id, &mut eh_unwind)?;
                    eh_catches = Some(id);
                }
                eh_catches
            }
            // On Windows x64 `RaiseException` is declared after the externs (eh_pads.rs).
            Kind::Resume => {
                has_pads = true;
                if unwind_resume.is_none() && crate::eh::catches(module.isa()) {
                    let sig = resume_signature(call_conv)?;
                    let id = module
                        .declare_function("_Unwind_Resume", Linkage::Import, &sig)
                        .map_err(|e| format!("codegen: declaring `_Unwind_Resume`: {e}"))?;
                    unwind_resume = Some(id);
                }
                None
            }
            Kind::Storage(call) => {
                crate::tls::data(module, &mut tls, call)?;
                None
            }
            Kind::Keys(call) => {
                let id = declare(module, Linkage::Local)?;
                let sig = make_signature(call_conv, &e.params, e.ret)?;
                // A `velt dev` version imports the session's key slot (dev/mod.rs), so every
                // version of the program uses one key per constant.
                let shared = matches!(naming, Naming::Dev(..));
                crate::tls::define_on_keys(
                    module,
                    call_conv,
                    &mut tls_keys,
                    call,
                    id,
                    sig,
                    shared,
                )?;
                Some(id)
            }
            Kind::Inline => None,
            // An import nothing uses would be an undefined symbol, which link.exe refuses.
            Kind::Import if !used => None,
            Kind::Import => Some(declare(module, Linkage::Import)?),
        });
    }
    let seh_pads = crate::eh_pads::declare(module, call_conv, has_pads, &mut eh_unwind)?;
    let mut roomy = match naming {
        Naming::Dev(..) => crate::dev::positions::texts(program),
        _ => Default::default(),
    };
    // A later version of `velt dev` fills slots of a type's table.
    let tables = match naming {
        Naming::Dev(..) => crate::dev::tables::whole(program),
        _ => Default::default(),
    };
    let mut statics = Vec::with_capacity(program.statics.len());
    for (i, s) in program.statics.iter().enumerate() {
        let (symbol, linkage, writable) = static_declaration(naming, i, s);
        let writable = writable || tables.contains_key(&i);
        let declared = match symbol {
            Some(symbol) => module.declare_data(&symbol, linkage, writable, false),
            None => module.declare_anonymous_data(writable, false),
        };
        statics.push(declared.map_err(|e| format!("codegen: declaring static #{i}: {e}"))?);
    }
    let targets = RelocTargets {
        funcs: &funcs,
        externs: &externs,
        statics: &statics,
    };
    roomy.extend(tables);
    // Defined after all declarations: relocations may point at any function, extern or static.
    for (i, s) in program.statics.iter().enumerate() {
        if naming.defines_static(i, s) {
            define_static(module, &targets, i, s, roomy.remove(&i))?;
        }
    }
    let decls = Declarations {
        funcs,
        externs,
        statics,
        tls,
        call_conv,
        unwind_resume,
        seh_pads,
    };
    Ok(Declared {
        decls,
        defs,
        eh,
        eh_unwind,
    })
}

/// The symbol static `i`, `s`, has in the module (`None`: anonymous), its linkage and whether it is
/// writable.
fn static_declaration<'a>(
    naming: &'a Naming,
    i: usize,
    s: &'a vir::StaticData,
) -> (Option<Cow<'a, str>>, Linkage, bool) {
    match (s.mutable, naming, &s.symbol) {
        // An earlier version's copy, which this one uses instead of its own.
        (_, Naming::Dev(_, shared, _), _) if shared.contains_key(&i) => {
            (Some(Cow::from(&shared[&i])), Linkage::Import, false)
        }
        // A static atomic's word, in a `velt dev` version: the session's (dev/mod.rs), so
        // every version changes the same one.
        (Some(id), Naming::Dev(..), _) => {
            let symbol = velt_vir::atomic::static_symbol(id);
            (Some(Cow::from(symbol)), Linkage::Import, true)
        }
        // A named static (vir invariant 13): the link's one copy, under its symbol.
        (mutable, _, Some(symbol)) => {
            let linkage = match s.linkage {
                vir::Linkage::Import => Linkage::Import,
                _ => Linkage::Hidden,
            };
            // A C variable (vir `StaticData::c_global`): the program writes it too.
            let writable = mutable.is_some() || s.c_global;
            (Some(Cow::from(symbol)), linkage, writable)
        }
        (mutable, _, None) => {
            // A position in a `velt dev` version: an edit that moves it writes the new text.
            let written = s.position && matches!(naming, Naming::Dev(..));
            (None, Linkage::Local, mutable.is_some() || written)
        }
    }
}

/// `_Unwind_Resume`'s signature.
pub(crate) fn resume_signature(call_conv: CallConv) -> CodegenResult<Signature> {
    make_signature(call_conv, &[vir::Ty::Ptr], vir::Ty::Unit)
}

impl Naming<'_> {
    /// Whether the module defines what calls and addresses of function `i`, `f`, refer to.
    pub(crate) fn defines(&self, i: usize, f: &vir::Function) -> bool {
        match self {
            // An imported function's code is in another object (vir.rs invariant 11).
            Naming::Program => f.linkage != vir::Linkage::Import,
            Naming::Dev(names, ..) => (names.get(i))
                .is_some_and(|n| n.trampoline.is_some() || n.code.as_ref() == Some(&n.reference)),
        }
    }

    /// Whether it defines static `i`, `s`.
    pub(crate) fn defines_static(&self, i: usize, s: &vir::StaticData) -> bool {
        static_declaration(self, i, s).1 != Linkage::Import
    }
}

/// Every function under its symbol, with its VIR linkage (an imported one as an import).
fn declare_program_functions<M: Module>(
    module: &mut M,
    program: &vir::Program,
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
        let sig = func_signature(module.isa(), Reached::Directly, program, f)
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
        let sig = func_signature(module.isa(), Reached::ByTrampoline, program, f)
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
