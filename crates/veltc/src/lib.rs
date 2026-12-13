//! Library side of the `velt` CLI: argument parsing ([`cli`]), module loading ([`loader`]), the
//! compilation pipeline ([`driver`], with [`backend`] selection and the [`link`] step), command
//! execution ([`commands`], incl. vpm and `velt test`)
//! the `velt dev` supervisor and JIT host ([`dev`]), and the `velt playground` server
//! ([`playground`]), terminal colors ([`style`]) and the `velt new` project [`templates`].
//! The binary (`src/main.rs`) is a thin wrapper so tests can drive everything directly.

/// `velt`'s allocator, the compiler's and, for the JIT's programs, the one their blocks come from
/// (the runtime's `velt_heap_alloc` and std's heap hooks call the same mimalloc). Declared by the
/// library, so the test binaries that drive it allocate the same way as `velt`.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(test)]
mod allocator_tests {
    extern "C" {
        /// mimalloc's: whether `p` points into its heap.
        fn mi_is_in_heap_region(p: *const std::ffi::c_void) -> bool;
    }

    /// The compiler's own blocks are mimalloc's, whichever crate links the runtime.
    #[test]
    fn velt_allocates_from_mimalloc() {
        let block = Box::new([7u8; 64]);
        // SAFETY: asks about an address; reads nothing through it.
        let ours = unsafe { mi_is_in_heap_region(block.as_ptr().cast()) };
        assert!(ours, "the global allocator is not mimalloc");
    }
}

pub mod backend;
pub mod build_cache;
pub mod cli;
pub mod commands;
pub mod debugger;
pub mod dev;
pub mod driver;
pub mod generate;
pub mod link;
pub mod native;
mod numbers_report;
pub mod playground;
pub mod style;
pub mod templates;
