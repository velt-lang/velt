//! One function of a module: translated and compiled on any thread, and defined in the module
//! (module.rs `build_module` runs both).

use cranelift_codegen::ir::UserFuncName;
use cranelift_codegen::isa::TargetIsa;
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{FuncId, Module, ModuleReloc};
use velt_vir::vir;

use crate::cache::{compile_one, CodeCache, Twins};
use crate::debug_info::{finished, frame_of, FunctionLines, Types};
use crate::function::{translate_function, Target};
use crate::ids::Func;
use crate::kept::{Code, CodeLines, Extent};
use crate::module::Naming;
use crate::unwind::FunctionUnwind;
use crate::CodegenResult;

/// The ISA of the start-up code (`vir::Function::baseline`): `isa`'s target and settings for the
/// baseline CPU of its architecture. `None` when the program has none, for WebAssembly, and for a
/// `velt dev` version, which runs on the machine that compiles it.
pub(super) fn baseline_isa(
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

/// The machine code of a function as the module takes it.
#[derive(Clone)]
pub(crate) struct Machine {
    pub bytes: Vec<u8>,
    pub align: u32,
    pub relocs: Vec<ModuleReloc>,
}

impl Machine {
    /// `code`, compiled from `func`, which is `id` in the module.
    fn new(
        id: FuncId,
        code: &cranelift_codegen::CompiledCode,
        func: &cranelift_codegen::ir::Function,
    ) -> Machine {
        let relocs = code.buffer.relocs().iter();
        Machine {
            bytes: code.buffer.data().to_vec(),
            align: code.buffer.alignment,
            relocs: (relocs.map(|r| ModuleReloc::from_mach_reloc(r, func, id))).collect(),
        }
    }
}

/// A function translated and compiled by a worker, ready to define. It holds only what the module
/// takes: up to a window of them (parallel.rs) wait for an earlier function, and Cranelift's own
/// data of a function (its IR, the tables of its code) is many times its code.
#[derive(Clone)]
pub(crate) struct Compiled {
    pub code: Machine,
    /// Its calls with cleanup pads, for the Itanium unwinder (eh.rs) and for Windows x64
    /// (eh_pads.rs); empty where the module has no such pads.
    pub sites: Vec<crate::eh::Site>,
    pub seh_rets: Vec<u32>,
    /// Its code came from the cache.
    pub hit: bool,
    pub unwind: Option<FunctionUnwind>,
    pub lines: Option<CodeLines>,
    /// Where the lines of `lines` in its file are counted from.
    pub start: vir::SrcLoc,
    /// All of those are its definition's.
    pub contained: bool,
}

pub(crate) enum Outcome<'a> {
    Compiled(Box<Compiled>),
    /// Compiled by an earlier build (kept/).
    Kept(&'a Code),
}

/// What the functions of a module are compiled with.
#[derive(Clone, Copy)]
pub(crate) struct Compiling<'a> {
    pub program: &'a vir::Program,
    pub cache: Option<&'a dyn CodeCache>,
    /// The program's functions compiled before this one, for one that isn't to be in `cache`.
    pub twins: Option<&'a Twins>,
    pub types: &'a Types<'a>,
}

/// A definition's start that no line is counted from: it is in no file.
pub(crate) const NOWHERE: vir::SrcLoc = vir::SrcLoc {
    file: u32::MAX,
    line: 0,
    col: 0,
};

/// Translate and compile `func` (function `at` of the program), whose definition is at `extent`
/// if that is known, on any thread. The code names everything, itself too, by the ids of ids.rs.
pub(crate) fn compile_function(
    target: &Target,
    of: &Compiling<'_>,
    at: vir::FuncId,
    extent: Option<Extent>,
    func: &vir::Function,
    builder_ctx: &mut FunctionBuilderContext,
) -> CodegenResult<Compiled> {
    let Compiling {
        program,
        cache,
        twins,
        types,
    } = *of;
    let id = Func::Vir(at.0).id();
    let mut ctx = Context::new();
    ctx.func.signature = crate::abi::func_signature(target.call_conv, program, func)?;
    ctx.func.name = UserFuncName::user(0, id.as_u32());
    let srclocs = translate_function(target, program, func, &mut ctx.func, builder_ctx)
        .map_err(|e| format!("codegen: in function `{}`: {e}", func.symbol))?;
    let (code, hit) = match (twins, cache) {
        (Some(twins), _) => {
            let isa = (target.isa(), func.baseline);
            twins.compile(isa, &mut ctx, &func.symbol)?
        }
        (None, Some(cache)) => {
            crate::cache::compile_cached(target.isa(), &mut ctx, &func.symbol, cache)?
        }
        (None, None) => {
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
    let rows = match program.files.is_empty() {
        true => None,
        false => FunctionLines::new(func, &code, &srclocs),
    };
    let start = extent.map_or_else(|| func.first_loc().unwrap_or(NOWHERE), |e| e.start);
    let contained =
        (rows.iter().flat_map(FunctionLines::locs)).all(|at| extent.is_some_and(|e| e.has(at)));
    let frame = frame_of(target.isa().triple());
    let lines = rows.map(|l| finished(&l, &program.files, start, types, frame));
    let sites = match target.unwinds {
        true => crate::eh::sites(&code, false),
        false => vec![],
    };
    let seh_rets = match target.seh_pads {
        true => crate::eh_pads::return_offsets(&code),
        false => vec![],
    };
    Ok(Compiled {
        code: Machine::new(id, &code, &ctx.func),
        sites,
        seh_rets,
        hit,
        unwind,
        lines,
        start,
        contained,
    })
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
    define_code(module, id, &Machine::new(id, code, &ctx.func), symbol)
}

/// Define `id` in `module` with `code`.
pub(super) fn define_code<M: Module>(
    module: &mut M,
    id: FuncId,
    code: &Machine,
    symbol: &str,
) -> CodegenResult<()> {
    module
        .define_function_bytes(id, u64::from(code.align), &code.bytes, &code.relocs)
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
