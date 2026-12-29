//! VIR types → Cranelift register types and C-ABI signatures, plus layout lookups.

use cranelift_codegen::ir::{self, types, AbiParam, Signature};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use target_lexicon::Architecture;
use velt_vir::vir::{self, AggId, AggLayout, Ty};

use crate::CodegenResult;

/// Cranelift register type for a scalar VIR type (`Bool` is `i8`); `None` for `Unit`/`Agg`.
pub(crate) fn cl_type(ty: Ty) -> Option<ir::Type> {
    Some(match ty {
        Ty::I8 | Ty::U8 | Ty::Bool => types::I8,
        Ty::I16 | Ty::U16 => types::I16,
        Ty::I32 | Ty::U32 => types::I32,
        Ty::I64 | Ty::U64 | Ty::Ptr => types::I64,
        Ty::F32 => types::F32,
        Ty::F64 => types::F64,
        Ty::V128 => types::I8X16,
        Ty::Unit | Ty::Agg(_) => return None,
    })
}

/// Cranelift type of a type already known to be scalar.
pub(crate) fn scalar_type(ty: Ty) -> ir::Type {
    cl_type(ty).expect("ICE: scalar_type called on a non-scalar type")
}

/// Bit width of a scalar type (0 for `Unit`/`Agg`).
pub(crate) fn int_bits(ty: Ty) -> u32 {
    cl_type(ty).map(|t| t.bits()).unwrap_or(0)
}

/// Normalize types for integer semantics: `Ptr` behaves like `U64`, `Bool` like `U8`.
pub(crate) fn as_int(ty: Ty) -> Option<Ty> {
    match ty {
        Ty::Ptr => Some(Ty::U64),
        Ty::Bool => Some(Ty::U8),
        t if t.is_int() => Some(t),
        _ => None,
    }
}

fn abi_param(ty: Ty) -> CodegenResult<AbiParam> {
    let Some(t) = cl_type(ty) else {
        bail!("type {ty:?} is not allowed in a signature")
    };
    // C ABI: sub-32-bit integers are extended (clang's signext/zeroext), so Rust/C callers
    // and callees agree on the upper bits.
    Ok(match ty {
        Ty::I8 | Ty::I16 => AbiParam::new(t).sext(),
        Ty::U8 | Ty::U16 | Ty::Bool => AbiParam::new(t).uext(),
        _ => AbiParam::new(t),
    })
}

/// C-ABI signature for scalar params and return (`Unit` return = no results).
pub(crate) fn make_signature(cc: CallConv, params: &[Ty], ret: Ty) -> CodegenResult<Signature> {
    let mut sig = Signature::new(cc);
    for &p in params {
        sig.params.push(abi_param(p)?);
    }
    if matches!(ret, Ty::Agg(_)) {
        // The only aggregate return in a Velt signature is a tag and
        // a payload. C struct returns go through words_or_ret.
        sig.returns.push(AbiParam::new(types::I8));
        sig.returns.push(AbiParam::new(types::I64));
    } else if ret != Ty::Unit {
        sig.returns.push(abi_param(ret)?);
    }
    Ok(sig)
}

/// The signature of a C function taking or returning C structs by value (`vir::ExternFn::c_abi`,
/// #2187 layer 3): a struct on the stack is a pointer the call copies from
/// (`StructArgument`), the result's slot a `StructReturn` pointer, and a struct result in
/// registers one return per word.
pub(crate) fn c_signature(
    cc: CallConv,
    program: &vir::Program,
    e: &vir::ExternFn,
) -> CodegenResult<Signature> {
    let Some(c) = &e.c_abi else {
        return make_signature(cc, &e.params, e.ret);
    };
    let mut sig = Signature::new(cc);
    // A variadic call shape's extern (`vir::CAbi::fixed`): the function's declared parameters,
    // as its other externs declare it (each call states its own signature, variadic.rs).
    let declared = c.fixed.map_or(e.params.len(), |n| n as usize);
    for (&p, &cp) in e.params.iter().zip(&c.params).take(declared) {
        sig.params.push(c_param(p, cp)?);
    }
    sig.returns = c_returns(program, e)?;
    Ok(sig)
}

/// How the calls of a module's functions get to them ([`convention`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Reached {
    /// By the call alone.
    Directly,
    /// Through a trampoline, which a `velt dev` version has for each (dev/trampoline.rs).
    ByTrampoline,
}

/// The convention of function `f`. One that keeps its callers' registers
/// (`vir::Function::keeps_registers`) has Cranelift's own for it on x86-64 outside Windows, where no
/// float register is kept over a call: the allocator gives a value two pieces, then reads it from memory
/// at each use, also in a loop that has no call.
///
/// Its caller may have a live value in any register, so nothing between the two may use one. A dev
/// version's trampoline and a linker's stub (of a symbol another object may define) use `r11`: only a
/// function internal to the module has it, whose calls are relative to its code (x86-64 has no thunks
/// for a call too far: the link fails). One defined elsewhere may be another backend's besides.
fn convention(isa: &dyn TargetIsa, reached: Reached, f: &vir::Function) -> CallConv {
    let cc = isa.default_call_conv();
    let x86_64 = isa.triple().architecture == Architecture::X86_64;
    let direct = reached == Reached::Directly && f.linkage == vir::Linkage::Internal;
    if !f.keeps_registers || !direct || cc != CallConv::SystemV || !x86_64 {
        return cc;
    }
    // It has no results: the registers they would be in are given back.
    debug_assert!(
        f.ret == Ty::Unit,
        "ICE: `{}` keeps registers and returns",
        f.symbol
    );
    CallConv::PreserveAll
}

/// The signature of function `f`: a function C calls taking or returning C structs by value
/// (`vir::Function::c_abi`) has its C one, as a C function Velt calls does ([`c_signature`]).
pub(crate) fn func_signature(
    isa: &dyn TargetIsa,
    reached: Reached,
    program: &vir::Program,
    f: &vir::Function,
) -> CodegenResult<Signature> {
    let Some(c) = &f.c_abi else {
        return make_signature(convention(isa, reached, f), &f.params, f.ret);
    };
    let mut sig = Signature::new(isa.default_call_conv());
    for (&p, &cp) in f.params.iter().zip(&c.params) {
        sig.params.push(c_param(p, cp)?);
    }
    sig.returns = words_or_ret(program, c.ret == vir::CRet::Words, f.ret)?;
    Ok(sig)
}

/// A C function's parameter of type `p` that crosses as `cp` (`vir::CParam`).
pub(crate) fn c_param(p: Ty, cp: vir::CParam) -> CodegenResult<AbiParam> {
    Ok(match cp {
        vir::CParam::Value => abi_param(p)?,
        // Cranelift's x64 ABI copies a stack argument in eightbytes: the size rounded up,
        // from the copy lowering pads to whole eightbytes (c_struct_call.rs).
        vir::CParam::ByVal { size, .. } => AbiParam::special(
            types::I64,
            ir::ArgumentPurpose::StructArgument(size.next_multiple_of(8)),
        ),
        vir::CParam::Sret { .. } => {
            AbiParam::special(types::I64, ir::ArgumentPurpose::StructReturn)
        }
    })
}

/// C extern `e`'s results: one per word of a struct in registers (`CRet::Words`), else its
/// result if it has one.
pub(crate) fn c_returns(program: &vir::Program, e: &vir::ExternFn) -> CodegenResult<Vec<AbiParam>> {
    let words = e.c_abi.as_ref().is_some_and(|c| c.ret == vir::CRet::Words);
    words_or_ret(program, words, e.ret)
}

/// The results of a C signature returning `ret`: one per word of a struct in registers
/// (`words`), else `ret` if it is one.
fn words_or_ret(program: &vir::Program, words: bool, ret: Ty) -> CodegenResult<Vec<AbiParam>> {
    Ok(match (words, ret) {
        (true, Ty::Agg(a)) => (aggregate(program, a)?.fields.iter())
            .map(|&(t, _)| abi_param(t))
            .collect::<CodegenResult<_>>()?,
        (_, Ty::Unit) => vec![],
        (_, t) => vec![abi_param(t)?],
    })
}

/// Layout of an aggregate, or an error for an unknown id.
pub(crate) fn aggregate(program: &vir::Program, id: AggId) -> CodegenResult<&AggLayout> {
    match program.aggs.get(id.0 as usize) {
        Some(a) => Ok(a),
        None => bail!("unknown aggregate #{}", id.0),
    }
}

/// Size and alignment of any type.
pub(crate) fn size_align(program: &vir::Program, ty: Ty) -> CodegenResult<(u32, u32)> {
    match ty {
        Ty::Agg(id) => {
            let layout = aggregate(program, id)?;
            Ok((layout.size, layout.align))
        }
        Ty::Unit => Ok((0, 1)),
        scalar => Ok((
            scalar.scalar_size().unwrap_or(0),
            scalar.scalar_align().unwrap_or(1),
        )),
    }
}

/// Check aggregate layouts: power-of-two alignment, known nested aggregates, fields in bounds.
pub(crate) fn validate_aggregates(program: &vir::Program) -> CodegenResult<()> {
    for (i, a) in program.aggs.iter().enumerate() {
        if a.align == 0 || !a.align.is_power_of_two() {
            bail!(
                "codegen: aggregate #{i} `{}`: alignment {} is not a power of two",
                a.name,
                a.align
            );
        }
        for (field, (field_ty, offset)) in a.fields.iter().enumerate() {
            let (field_size, _) = size_align(program, *field_ty)
                .map_err(|e| format!("codegen: aggregate #{i} `{}` field {field}: {e}", a.name))?;
            if u64::from(*offset) + u64::from(field_size) > u64::from(a.size) {
                bail!(
                    "codegen: aggregate #{i} `{}` field {field} (offset {offset}) exceeds its size {}",
                    a.name,
                    a.size
                );
            }
        }
    }
    Ok(())
}
