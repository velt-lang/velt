//! The words of std's process statics (std/lang/hooks/process_statics.velt, velt_common
//! `std_hooks/prebuilt.rs` "State") in a `velt dev` host: `velt` defines one per process static
//! a native program shares (`prebuilt::shares_static`; the WebAssembly executor's are ordinary
//! static atomics natively), under its symbol (`velt_process_<name>`), in C (src/dev/host.c),
//! and exports it (veltc `build.rs`). The JIT session takes them for the program's words
//! (velt_codegen_cl `dev/mod.rs`, `static_atomic_words`), and std's hook library
//! (`std_cache/prebuilt_jit.rs`) imports them from `velt`, so the program and every library a
//! reload loads use one word per process static for the life of the process.

use std::sync::atomic::AtomicU64;

extern "C" {
    // src/dev/host.c: `uint64_t`s, which the code using them reads and writes atomically.
    /// `STR_EPOCH`.
    static velt_process_str_epoch: AtomicU64;
    /// `CLOCK_FREQUENCY`.
    static velt_process_clock_frequency: AtomicU64;
    /// `HEAP_CHECK`: std's checking allocator, which the JIT doesn't use (driver/heap_hooks.rs):
    /// its word stays 0.
    static velt_process_heap_check: AtomicU64;
}

/// Each word's symbol and address, for the JIT session's symbol table.
pub(crate) fn words() -> [(&'static str, *const u8); 3] {
    [
        (
            "velt_process_str_epoch",
            (&raw const velt_process_str_epoch).cast(),
        ),
        (
            "velt_process_clock_frequency",
            (&raw const velt_process_clock_frequency).cast(),
        ),
        (
            "velt_process_heap_check",
            (&raw const velt_process_heap_check).cast(),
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
pub(crate) fn mimalloc() -> [(&'static str, *const u8); 9] {
    use libmimalloc_sys as mi;
    extern "C" {
        // In the mimalloc library libmimalloc-sys builds; their bindings are behind the crate's
        // `extended` feature. std's start sets an option's default with the first, and an idle
        // worker gives freed pages back with the second (heap_mimalloc.velt `blockTrim`).
        fn mi_option_set_default(option: i32, value: std::ffi::c_long);
        fn mi_collect(force: bool);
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
        ("mi_collect", mi_collect as *const u8),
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

    /// Every C function std's mimalloc hooks declare is in the table: one missing fails every
    /// `velt dev` program that reaches it at load ("not found in the libraries loaded").
    #[test]
    fn the_table_has_every_function_the_mimalloc_hooks_declare() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../std/lang/hooks/heap_mimalloc.velt"
        );
        let src = std::fs::read_to_string(path).expect("std/lang/hooks/heap_mimalloc.velt");
        let declared: Vec<&str> = (src.lines())
            .filter_map(|l| l.strip_prefix("declare c(\"c\") function "))
            .map(|l| l.split('(').next().unwrap_or(l))
            .collect();
        assert!(declared.contains(&"mi_malloc"), "{declared:?}");
        let table: Vec<&str> = mimalloc().iter().map(|(s, _)| *s).collect();
        for f in &declared {
            assert!(table.contains(f), "`{f}` is missing from `mimalloc()`");
        }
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
