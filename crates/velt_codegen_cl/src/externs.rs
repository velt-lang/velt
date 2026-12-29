//! What a program's externs are to the module that uses them ([`Kind`]), and which of them its
//! code uses. The optimizer leaves some behind: the allocator's, which std's heap hooks take the
//! place of (velt_opt `heap_calls`).

use cranelift_codegen::ir;
use cranelift_codegen::isa::{CallConv, TargetIsa};
use velt_vir::fingerprint::operands;
use velt_vir::simd::SimdCall;
use velt_vir::tls::TlsCall;
use velt_vir::vir::{Callee, Const, ExternFn, ExternId, Function, Operand, Program, Terminator};

use crate::abi::{c_signature, make_signature};
use crate::module::Naming;
use crate::CodegenResult;

/// What an extern is to a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `velt_simd_cpuid` and `velt_simd_xgetbv` on x86-64: functions the module defines
    /// (cpuid.rs).
    Cpu(SimdCall),
    /// Catching a Velt panic: a function the module defines (eh.rs).
    Try,
    /// Whether [`Kind::Try`] catches: a constant the module defines (eh.rs).
    Catches,
    /// Continuing an unwind from a cleanup pad: emitted in place (function/terminator.rs), as a
    /// call of `_Unwind_Resume` where calls unwind, of `RaiseException` on Windows x64.
    Resume,
    /// A thread-local value, inline on thread-local storage the module defines (tls.rs).
    Storage(TlsCall),
    /// One without such storage: a function the module defines on the operating system's thread
    /// keys.
    Keys(TlsCall),
    /// An operation emitted inline (function/simd.rs, function/atomic.rs, and the math operations:
    /// `math_value`): nothing to link, so no undefined symbol in the object either.
    Inline,
    /// A function from elsewhere.
    Import,
}

impl Kind {
    /// What `e` is in a module for `isa`.
    pub(crate) fn of(isa: &dyn TargetIsa, naming: &Naming, e: &ExternFn) -> Kind {
        let simd = SimdCall::of_symbol(&e.symbol);
        if let Some(call) = simd.filter(|call| crate::cpuid::kind(isa, call).is_some()) {
            return Kind::Cpu(call);
        }
        if velt_vir::eh::is_try(&e.symbol) {
            return Kind::Try;
        }
        if velt_vir::eh::is_resume(&e.symbol) {
            return Kind::Resume;
        }
        if velt_vir::eh::is_catches(&e.symbol) {
            return Kind::Catches;
        }
        if let Some(call) = TlsCall::of_symbol(&e.symbol) {
            if crate::tls::native(isa) {
                return Kind::Storage(call);
            }
            // One the loaded hook library defines (its objects' values): the program calls its
            // accessor there, so both use the library's value on each thread.
            let library = matches!(naming, Naming::Dev(..))
                && crate::hook_libraries::lookup(&e.symbol).is_some();
            return match library {
                true => Kind::Import,
                false => Kind::Keys(call),
            };
        }
        if simd.is_some()
            || velt_vir::atomic::AtomicCall::of_symbol(&e.symbol).is_some()
            || velt_vir::field::FieldOp::of_symbol(&e.symbol).is_some()
            || velt_vir::math::MathOp::of_extern(e).is_some()
        {
            return Kind::Inline;
        }
        Kind::Import
    }

    /// Whether the module has a function of its own for it; `None` where code calls none.
    pub(crate) fn defined(self) -> Option<bool> {
        match self {
            Kind::Cpu(_) | Kind::Try | Kind::Catches | Kind::Keys(_) => Some(true),
            Kind::Import => Some(false),
            Kind::Resume | Kind::Storage(_) | Kind::Inline => None,
        }
    }

    /// The signature `e`, which is of this kind, is called with.
    pub(crate) fn signature(
        self,
        call_conv: CallConv,
        program: &Program,
        e: &ExternFn,
    ) -> CodegenResult<ir::Signature> {
        let sig = match self {
            Kind::Try => {
                let (params, ret) = velt_vir::eh::try_signature();
                make_signature(call_conv, &params, ret)
            }
            Kind::Catches => {
                let (params, ret) = velt_vir::eh::catches_signature();
                make_signature(call_conv, &params, ret)
            }
            // C structs by value (#2187 layer 3).
            Kind::Import if e.c_abi.is_some() => return c_signature(call_conv, program, e),
            _ => make_signature(call_conv, &e.params, e.ret),
        };
        sig.map_err(|err| format!("codegen: function `{}`: {err}", e.symbol))
    }
}

/// For each extern of `program`: whether a function calls it or takes its address, or a static
/// holds it.
pub(crate) fn used(program: &Program) -> Vec<bool> {
    let by_code = crate::bodies::each(&program.funcs, |f| used_by(&f.whole()));
    used_of(program, by_code.into_iter().flatten())
}

/// The externs `f` calls or takes the address of.
pub(crate) fn used_by(f: &Function) -> Vec<ExternId> {
    let mut by_code = vec![];
    for block in &f.blocks {
        if let Terminator::Call {
            callee: Callee::Extern(id),
            ..
        } = &block.term
        {
            by_code.push(*id);
        }
    }
    for operand in operands(f) {
        if let Operand::Const(Const::Extern(id), _) = operand {
            by_code.push(*id);
        }
    }
    by_code
}

/// [`used`], where the functions use the externs `by_code`.
pub(crate) fn used_of(program: &Program, by_code: impl IntoIterator<Item = ExternId>) -> Vec<bool> {
    let mut used = vec![false; program.externs.len()];
    let held = program.statics.iter().flat_map(|s| &s.relocs);
    let by_statics = held.filter_map(|(_, target)| match target {
        Const::Extern(id) => Some(*id),
        _ => None,
    });
    for id in by_code.into_iter().chain(by_statics) {
        if let Some(u) = used.get_mut(id.0 as usize) {
            *u = true;
        }
    }
    used
}
