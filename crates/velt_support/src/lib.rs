//! The archive every native Velt program links, beside the `velt` a build makes:
//! `libvelt_support.a` (`velt_support.lib` on Windows). It holds mimalloc, which std's heap hooks
//! call (std/lang/hooks/heap.velt), and the compiler helpers that mimalloc's and LLVM's code call
//! (Rust's compiler_builtins, from the Rust toolchain). The build script makes it; this crate has
//! no code, and no program links it.
#![no_std]
