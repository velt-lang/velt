//! A C function's signature when it takes or returns C structs by value (`vir::ExternFn::c_abi`,
//! #2187 layer 3): what clang emits for the classification lowering made. A struct in registers
//! is already scalar parameters; what is left is a pointer that stands for a struct on the stack
//! (`byval`) or for the result's slot (`sret`), and a result of two words (`{ a, b }`).

use velt_vir::vir::{self, CParam, CRet, Ty};

use crate::types::{abi_ret, abi_type, scalar_type};
use crate::CodegenResult;

/// Parameter `k` of C extern `e` (of type `t`), as declared and as passed at a call: its type
/// with its attributes.
pub(crate) fn param(e: &vir::ExternFn, k: usize, t: Ty) -> CodegenResult<String> {
    param_as(e.c_abi.as_ref().and_then(|c| c.params.get(k)), t)
}

/// A parameter of type `t` crossing as `c` (`CParam::Value` when `None`).
fn param_as(c: Option<&CParam>, t: Ty) -> CodegenResult<String> {
    Ok(match c {
        Some(&CParam::ByVal { size, align }) => format!("ptr byval([{size} x i8]) align {align}"),
        Some(&CParam::Sret { size, align }) => {
            format!("ptr noalias sret([{size} x i8]) align {align}")
        }
        _ => abi_type(t)?,
    })
}

/// How many of C extern `e`'s parameters are its declared ones: all, but for a variadic call
/// shape's extern (`vir::CAbi::fixed`), whose further ones are a call's variadic arguments.
pub(crate) fn declared(e: &vir::ExternFn) -> usize {
    match e.c_abi.as_ref().and_then(|c| c.fixed) {
        Some(n) => (n as usize).min(e.params.len()),
        None => e.params.len(),
    }
}

/// The result of C extern `e`: `{ a }` or `{ a, b }` for a struct in registers, as `abi_ret`
/// otherwise.
pub(crate) fn ret(program: &vir::Program, e: &vir::ExternFn) -> CodegenResult<String> {
    match words(program, e) {
        Some(ws) => Ok(words_type(&ws)),
        None => abi_ret(e.ret),
    }
}

/// The parameters of `define` of a function C calls taking or returning C structs by value
/// (`vir::Function::c_abi`), named `%p<i>`: its `byval` and `sret` pointers as a `declare` of
/// it has them, its scalars without extension attributes (as `module::parameters` gives a
/// function C calls).
pub(crate) fn definition_params(f: &vir::Function, c: &vir::CAbi) -> CodegenResult<String> {
    let mut parts = vec![];
    for (k, (&t, cp)) in f.params.iter().zip(&c.params).enumerate() {
        let ty = match cp {
            CParam::Value => crate::types::llvm_type(t)
                .ok_or_else(|| format!("type {t:?} is not allowed in a signature"))?
                .to_string(),
            cp => param_as(Some(cp), t)?,
        };
        parts.push(format!("{ty} %p{k}"));
    }
    Ok(parts.join(", "))
}

/// The result type of `define` of a function C calls (`vir::Function::c_abi`): `{ a, b }` for a
/// struct in registers, as `abi_ret` otherwise.
pub(crate) fn definition_ret(
    program: &vir::Program,
    f: &vir::Function,
    c: &vir::CAbi,
) -> CodegenResult<String> {
    match (c.ret, f.ret) {
        (CRet::Words, Ty::Agg(a)) => {
            let l = (program.aggs.get(a.0 as usize))
                .ok_or_else(|| format!("unknown aggregate #{}", a.0))?;
            let ws: Vec<Ty> = l.fields.iter().map(|&(t, _)| t).collect();
            Ok(words_type(&ws))
        }
        _ => abi_ret(f.ret),
    }
}

/// The LLVM type of a struct result in registers of `words`.
pub(crate) fn words_type(words: &[Ty]) -> String {
    let ts: Vec<&str> = words.iter().map(|&t| scalar_type(t)).collect();
    format!("{{ {} }}", ts.join(", "))
}

/// The words of C extern `e`'s struct result in registers (`CRet::Words`), if it has one.
pub(crate) fn words(program: &vir::Program, e: &vir::ExternFn) -> Option<Vec<Ty>> {
    let c = e.c_abi.as_ref()?;
    let Ty::Agg(a) = e.ret else { return None };
    if c.ret != CRet::Words {
        return None;
    }
    let l = program.aggs.get(a.0 as usize)?;
    Some(l.fields.iter().map(|&(t, _)| t).collect())
}
