//! A C struct among a variadic call's further arguments (`...`), where the target's variadic
//! convention passes it otherwise than a named argument (clang's `AArch64ABIInfo` with its
//! Darwin and Win64 kinds, `WebAssemblyABIInfo`). x86-64 System V, Win64 and AAPCS64 on Linux
//! pass variadic arguments as named ones; so do the other targets' fixed arguments, but for
//! Windows on arm64's:
//! - **Apple arm64**: every variadic argument is on the stack, so a struct of 16 bytes or less,
//!   and an HFA of any size, crosses as its bytes in eightbytes (`I64` words, each in its 8-byte
//!   slot), and a larger one by reference.
//! - **Windows on arm64**: a variadic function's arguments, fixed ones too, have no HFA rule and
//!   no vector registers: a struct of 16 bytes or less crosses as its bytes in eightbytes in
//!   integer registers, a larger one by reference. Its result comes back as a non-variadic
//!   function's.
//! - **wasm32**: as a named argument. A struct of one scalar narrower than 32 bits crosses as a
//!   32-bit word, as a variadic call's further arguments are (`vir::ExternFn::variadic`), the
//!   same bytes: each takes a 4-byte slot at least. An `f32` stays one (a `double` slot would
//!   be another layout).

use super::{aapcs64, int_words, wasm32, Arg, Pass, Plan, StructShape};
use crate::vir::Ty;

/// A struct in eightbytes if it is 16 bytes or less, by reference otherwise.
fn words_or_reference(s: &StructShape) -> Pass {
    match s.size <= 16 {
        true => Pass::Words(int_words(s.size)),
        false => Pass::Indirect,
    }
}

/// Apple arm64: the first `fixed` arguments as named ones, the further ones on the stack.
pub(super) fn apple(args: &[Arg], ret: Option<&StructShape>, fixed: usize) -> Plan {
    let mut plan = aapcs64::classify(&args[..fixed], ret, true);
    plan.args.extend(args[fixed..].iter().map(|a| match a {
        Arg::Scalar(_) => Pass::Value,
        Arg::Struct(s) if aapcs64::hfa(s).is_some() => Pass::Words(int_words(s.size)),
        Arg::Struct(s) => words_or_reference(s),
    }));
    plan
}

/// Windows on arm64, a variadic function's call.
pub(super) fn windows_arm64(args: &[Arg], ret: Option<&StructShape>) -> Plan {
    let ret = aapcs64::classify(&[], ret, false).ret;
    let args = (args.iter())
        .map(|a| match a {
            Arg::Scalar(_) => Pass::Value,
            Arg::Struct(s) => words_or_reference(s),
        })
        .collect();
    Plan { args, ret }
}

/// wasm32: as named arguments, a further one-scalar struct's word widened to 32 bits.
pub(super) fn wasm(args: &[Arg], ret: Option<&StructShape>, fixed: usize) -> Plan {
    let mut plan = wasm32::classify(args, ret);
    for p in &mut plan.args[fixed..] {
        if let Pass::Words(w) = p {
            for t in w.iter_mut() {
                *t = match *t {
                    Ty::I8 | Ty::I16 => Ty::I32,
                    Ty::U8 | Ty::U16 | Ty::Bool => Ty::U32,
                    t => t,
                };
            }
        }
    }
    plan
}
