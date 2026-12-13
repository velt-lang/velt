//! The words of std's process statics (std/lang/hooks/process_statics.velt, velt_common
//! `std_hooks/prebuilt.rs` "State") in a `velt dev` host: `velt` defines one per process static
//! a native program shares (`prebuilt::shares_static`; the WebAssembly executor's are ordinary
//! static atomics natively), under its symbol (`velt_process_<name>`), and exports it (veltc `build.rs`). The JIT session takes them for the program's words (velt_codegen_cl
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

/// The functions of mimalloc std's heap hooks call (std/lang/hooks/heap_mimalloc.velt): `velt dev`'s
/// programs allocate with `velt`'s own mimalloc, its global allocator, and the hook library takes
/// them from `velt` too (veltc `build.rs` exports them).
pub(crate) fn mimalloc() -> [(&'static str, *const u8); 8] {
    use libmimalloc_sys as mi;
    extern "C" {
        // In the mimalloc library libmimalloc-sys builds; its binding is behind the crate's
        // `extended` feature. std's start sets an option's default with it (heap_mimalloc.velt).
        fn mi_option_set_default(option: i32, value: std::ffi::c_long);
    }
    [
        ("mi_malloc", mi::mi_malloc as *const u8),
        ("mi_malloc_aligned", mi::mi_malloc_aligned as *const u8),
        ("mi_realloc", mi::mi_realloc as *const u8),
        ("mi_realloc_aligned", mi::mi_realloc_aligned as *const u8),
        ("mi_free", mi::mi_free as *const u8),
        ("mi_zalloc", mi::mi_zalloc as *const u8),
        ("mi_zalloc_aligned", mi::mi_zalloc_aligned as *const u8),
        ("mi_option_set_default", mi_option_set_default as *const u8),
    ]
}

/// The JIT session's symbol table, all that a program takes from `velt`: the process statics'
/// words and mimalloc's functions.
pub(crate) fn symbol_table() -> Vec<(&'static str, *const u8)> {
    (words().into_iter()).chain(mimalloc()).collect()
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

    /// Windows exports by name (`host_exports.rs`): every word as data, every function of
    /// mimalloc's the objects call, and the forwards of `calls_out.rs` (its own test), no other.
    #[test]
    fn windows_exports_the_words_and_mimalloc_by_name() {
        use super::super::host_exports::{HOST_DATA, HOST_FUNCTIONS};
        let words: Vec<&str> = words().iter().map(|(s, _)| *s).collect();
        assert_eq!(HOST_DATA, words);
        let mimalloc: Vec<&str> = mimalloc().iter().map(|(s, _)| *s).collect();
        let exported: Vec<&str> = (HOST_FUNCTIONS.iter().copied())
            .filter(|f| f.starts_with("mi_"))
            .collect();
        assert_eq!(exported, mimalloc);
    }
}
