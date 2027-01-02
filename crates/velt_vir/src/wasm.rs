//! WebAssembly's own instructions that std reaches as externs: what each `velt_wasm_*` extern
//! means (rt_abi.md "WebAssembly's instructions").
//!
//! No runtime function exists behind these symbols: the LLVM backend emits each call as the
//! instruction, and only where it builds for WebAssembly; std declares them only in its
//! WebAssembly variants (std/process/memory_wasm.velt). A call of one may observe memory growing,
//! so passes treat it as any other extern ([`crate::math::effects`] gives `Any`), never as
//! arithmetic that could move across an allocation.

use crate::vir::{Function, Linkage, Ty};

/// Is `f` an export of the program's own (`@export`), which a module for a JS host keeps as one of the
/// module's? std's have names of their own, which the linker is told.
pub fn is_program_export(f: &Function) -> bool {
    f.linkage == Linkage::Export
        && f.called_by_name
        && !f.symbol.starts_with("velt_")
        && !crate::lower::js_host_export(&f.symbol)
}

/// What a `velt_wasm_*` extern does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WasmCall {
    /// `() -> u32`: `memory.size` of memory 0, the linear memory's size in 64 KiB pages.
    MemorySize,
    /// `(pages: u32) -> i32`: `memory.grow` of memory 0; its size before, -1 when it can't grow.
    MemoryGrow,
    /// `(address: u32, expected: u32, ns: i64) -> i32`: `memory.atomic.wait32`: sleeps while the
    /// word holds `expected`, until a notify (0), at once when it holds another value (1), or
    /// after `ns` nanoseconds (2; negative: no limit). Only in a program of several threads.
    AtomicWait32,
    /// `(address: u32, count: u32) -> i32`: `memory.atomic.notify`: wakes up to `count` threads
    /// that wait on the word; how many it woke. Only in a program of several threads.
    AtomicNotify,
}

impl WasmCall {
    /// Every call, for tests and tables.
    pub const ALL: [WasmCall; 4] = [
        WasmCall::MemorySize,
        WasmCall::MemoryGrow,
        WasmCall::AtomicWait32,
        WasmCall::AtomicNotify,
    ];

    /// The extern's symbol.
    pub fn symbol(self) -> &'static str {
        match self {
            WasmCall::MemorySize => "velt_wasm_memory_size",
            WasmCall::MemoryGrow => "velt_wasm_memory_grow",
            WasmCall::AtomicWait32 => "velt_wasm_atomic_wait32",
            WasmCall::AtomicNotify => "velt_wasm_atomic_notify",
        }
    }

    /// The call a `velt_wasm_*` symbol names, if it names one.
    pub fn of_symbol(symbol: &str) -> Option<WasmCall> {
        WasmCall::ALL.into_iter().find(|c| c.symbol() == symbol)
    }

    /// The VIR signature the extern must have.
    pub fn signature(self) -> (&'static [Ty], Ty) {
        match self {
            WasmCall::MemorySize => (&[], Ty::U32),
            WasmCall::MemoryGrow => (&[Ty::U32], Ty::I32),
            WasmCall::AtomicWait32 => (&[Ty::U32, Ty::U32, Ty::I64], Ty::I32),
            WasmCall::AtomicNotify => (&[Ty::U32, Ty::U32], Ty::I32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_round_trip() {
        for c in WasmCall::ALL {
            assert_eq!(WasmCall::of_symbol(c.symbol()), Some(c));
        }
        assert_eq!(WasmCall::of_symbol("velt_wasm_memory_copy"), None);
        assert_eq!(WasmCall::of_symbol("memory_size"), None);
    }

    #[test]
    fn memory_size_moves_with_nothing() {
        // Not arithmetic: the size changes when memory grows, so no pass may treat the call as
        // a pure value (hoisted out of a loop that allocates, or merged with an earlier one).
        assert_eq!(
            crate::math::effects(WasmCall::MemorySize.symbol()),
            crate::math::Effects::Any
        );
    }
}
