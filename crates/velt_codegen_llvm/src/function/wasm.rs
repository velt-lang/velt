//! The `velt_wasm_*` externs (`velt_vir::wasm`) as WebAssembly's instructions: LLVM's
//! `llvm.wasm.*` intrinsics, which exist only when building for WebAssembly. std declares them
//! only in its WebAssembly variants, so one met building for another target is a codegen error.

use velt_vir::vir::{Callee, Ty};
use velt_vir::wasm::WasmCall;

use super::Emitter;
use crate::simd::Arch;
use crate::CodegenResult;

impl Emitter<'_> {
    /// The WebAssembly instruction `callee` is, if it is a `velt_wasm_*` extern.
    pub(super) fn wasm_call(&self, callee: &Callee) -> Option<WasmCall> {
        let Callee::Extern(id) = callee else {
            return None;
        };
        WasmCall::of_symbol(&self.program.externs.get(id.0 as usize)?.symbol)
    }

    /// Emit `call` as its instruction, returning its result.
    pub(super) fn wasm(
        &mut self,
        call: WasmCall,
        params: &[Ty],
        ret: Ty,
        args: &[String],
    ) -> CodegenResult<Option<String>> {
        let (want_params, want_ret) = call.signature();
        if params != want_params || ret != want_ret {
            bail!(
                "ICE: `{}` declared as {params:?} -> {ret:?}, not {want_params:?} -> {want_ret:?}",
                call.symbol()
            );
        }
        if self.simd != Arch::Wasm {
            bail!(
                "`{}` is a WebAssembly instruction, called in a build for another target",
                call.symbol()
            );
        }
        Ok(Some(match call {
            WasmCall::MemorySize => {
                self.intrinsics
                    .need("declare i32 @llvm.wasm.memory.size.i32(i32)".into());
                self.inst("call i32 @llvm.wasm.memory.size.i32(i32 0)")
            }
            WasmCall::MemoryGrow if self.threads => self.grown_for_all(&args[0]),
            WasmCall::MemoryGrow => {
                self.intrinsics
                    .need("declare i32 @llvm.wasm.memory.grow.i32(i32, i32)".into());
                self.inst(format_args!(
                    "call i32 @llvm.wasm.memory.grow.i32(i32 0, i32 {})",
                    args[0]
                ))
            }
            WasmCall::AtomicWait32 => {
                self.intrinsics
                    .need("declare i32 @llvm.wasm.memory.atomic.wait32(ptr, i32, i64)".into());
                let at = self.inst(format_args!("inttoptr i32 {} to ptr", args[0]));
                self.inst(format_args!(
                    "call i32 @llvm.wasm.memory.atomic.wait32(ptr {at}, i32 {}, i64 {})",
                    args[1], args[2]
                ))
            }
            WasmCall::AtomicNotify => {
                self.intrinsics
                    .need("declare i32 @llvm.wasm.memory.atomic.notify(ptr, i32)".into());
                let at = self.inst(format_args!("inttoptr i32 {} to ptr", args[0]));
                self.inst(format_args!(
                    "call i32 @llvm.wasm.memory.atomic.notify(ptr {at}, i32 {})",
                    args[1]
                ))
            }
        }))
    }
}
