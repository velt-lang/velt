//! One function of a module: translated and compiled on any thread, and defined in the module
//! (module.rs `build_module` runs both).

use cranelift_codegen::ir::UserFuncName;
use cranelift_codegen::isa::TargetIsa;
use cranelift_codegen::Context;
use cranelift_frontend::FunctionBuilderContext;
use cranelift_module::{FuncId, Module, ModuleReloc};
use velt_vir::vir;

use crate::cache::{compile_one, CodeCache};
use crate::debug_info::{finished, frame_of, FunctionLines, Types};
use crate::function::{translate_function, LibFunction, Target, Translation};
use crate::kept::{Code, CodeLines};
use crate::module::{Declarations, Naming};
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

/// A function translated and compiled by a worker, ready to define.
pub(crate) struct Compiled {
    pub ctx: Context,
    /// Its machine code (`cache::compile_cached` gives it rather than leaving it in `ctx`).
    pub code: cranelift_codegen::CompiledCode,
    /// Its code came from the cache.
    pub hit: bool,
    pub unwind: Option<FunctionUnwind>,
    pub lines: Option<CodeLines>,
}

pub(crate) enum Outcome<'a> {
    Compiled(Box<Compiled>),
    /// It calls a C library function the module has not declared yet.
    NeedsLib(LibFunction),
    /// Compiled by an earlier build (kept/).
    Kept(&'a Code),
}

/// What the functions of a module are compiled with.
#[derive(Clone, Copy)]
pub(crate) struct Compiling<'a> {
    pub program: &'a vir::Program,
    pub decls: &'a Declarations,
    pub cache: Option<&'a dyn CodeCache>,
    pub types: &'a Types<'a>,
}

/// Translate and compile `func` (declared as `id`), on any thread.
pub(crate) fn compile_function(
    target: &Target,
    of: &Compiling<'_>,
    id: FuncId,
    func: &vir::Function,
    builder_ctx: &mut FunctionBuilderContext,
) -> CodegenResult<Outcome<'static>> {
    let Compiling {
        program,
        decls,
        cache,
        types,
    } = *of;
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
        false => FunctionLines::new(func, &code, &srclocs)
            .map(|l| finished(&l, &program.files, types, frame_of(target.isa().triple()))),
    };
    Ok(Outcome::Compiled(Box::new(Compiled {
        ctx,
        code,
        hit,
        unwind,
        lines,
    })))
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
    define_code(module, id, code, &ctx.func, symbol).map(|_| ())
}

/// Define `id` in `module` with `code`, compiled from `func`; its relocations.
pub(super) fn define_code<M: Module>(
    module: &mut M,
    id: FuncId,
    code: &cranelift_codegen::CompiledCode,
    func: &cranelift_codegen::ir::Function,
    symbol: &str,
) -> CodegenResult<Vec<ModuleReloc>> {
    let relocs: Vec<ModuleReloc> = code
        .buffer
        .relocs()
        .iter()
        .map(|reloc| ModuleReloc::from_mach_reloc(reloc, func, id))
        .collect();
    let alignment = u64::from(code.buffer.alignment);
    module
        .define_function_bytes(id, alignment, code.buffer.data(), &relocs)
        .map_err(|e| format!("codegen: defining function `{symbol}` failed: {e:?}"))?;
    Ok(relocs)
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
