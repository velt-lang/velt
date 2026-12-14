//! The archive every native Velt program links, beside the `velt` a build makes:
//! `libvelt_support.a` (`velt_support.lib` on Windows). It holds mimalloc, which std's heap hooks
//! call (std/lang/hooks/heap.velt), and the compiler helpers that LLVM's code calls (LLVM's
//! compiler-rt builtins, `compiler-rt/`; on Linux arm64 and WebAssembly Rust's compiler_builtins).
//! The build script makes it; this crate has no code, and no program links it.
#![no_std]
