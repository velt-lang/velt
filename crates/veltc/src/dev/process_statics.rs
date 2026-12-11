//! The words of std's process statics (std/lang/hooks/process_statics.velt, velt_common
//! `std_hooks/prebuilt.rs` "State") in a `velt dev` host: `velt` defines one per process static
//! a native program shares (`prebuilt::shares_static`; the WebAssembly executor's are ordinary
//! static atomics natively), under its symbol (`velt_process_<name>`), and exports it as it exports the runtime's symbols
//! (veltc `build.rs`). The JIT session takes them for the program's words (velt_codegen_cl
//! `dev/mod.rs`, `static_atomic_words`), and std's hook library (`std_cache/prebuilt_jit.rs`)
//! imports them from `velt`, so the program and every library a reload loads use one word per
//! process static for the life of the process.

#![allow(non_upper_case_globals)]

use std::sync::atomic::AtomicU64;

/// `STR_EPOCH`.
#[no_mangle]
pub static velt_process_str_epoch: AtomicU64 = AtomicU64::new(0);

/// `CLOCK_FREQUENCY`.
#[no_mangle]
pub static velt_process_clock_frequency: AtomicU64 = AtomicU64::new(0);

/// `HEAP_CHECK`: std's checking allocator, which the JIT doesn't use (driver/heap_hooks.rs): its
/// word stays 0.
#[no_mangle]
pub static velt_process_heap_check: AtomicU64 = AtomicU64::new(0);

/// Each word's symbol and address, for the JIT session's symbol table.
pub(crate) fn words() -> [(&'static str, *const u8); 3] {
    [
        (
            "velt_process_str_epoch",
            &velt_process_str_epoch as *const AtomicU64 as *const u8,
        ),
        (
            "velt_process_clock_frequency",
            &velt_process_clock_frequency as *const AtomicU64 as *const u8,
        ),
        (
            "velt_process_heap_check",
            &velt_process_heap_check as *const AtomicU64 as *const u8,
        ),
    ]
}

/// Does `velt` define the word of the process static whose symbol is `symbol`?
pub(crate) fn defines(symbol: &str) -> bool {
    words().iter().any(|(s, _)| *s == symbol)
}

/// The JIT session's symbol table: the runtime's symbols, the process statics' words, and the
/// exit that reports first (`exit.rs`).
pub(crate) fn symbol_table() -> Vec<(&'static str, *const u8)> {
    let mut symbols = velt_rt_host::abi_symbols::symbol_table();
    symbols.extend(words());
    symbols.extend(super::exit::symbols());
    symbols
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::hook_sig::Sig;
    use velt_common::std_hooks::{prebuilt, HOOKS};

    /// `velt` defines a word for every process static of std a native program shares under its
    /// symbol, and no other: the ones only the executor's object on WebAssembly shares
    /// (`prebuilt::shares_static`) are ordinary static atomics natively, and `velt dev` is native.
    #[test]
    fn the_host_defines_every_process_static() {
        let mut std: Vec<String> = (HOOKS.iter())
            .filter(|h| matches!(h.sig, Sig::ProcessStatic) && prebuilt::shares_static(h, false))
            .map(prebuilt::static_symbol)
            .collect();
        let mut host: Vec<String> = words().iter().map(|(s, _)| s.to_string()).collect();
        std.sort_unstable();
        host.sort_unstable();
        assert_eq!(host, std);
        assert!(defines("velt_process_str_epoch"));
        assert!(!defines("velt_process_nothing"));
    }
}
