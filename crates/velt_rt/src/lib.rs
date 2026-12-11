//! Velt runtime: allocation and the runtime's own fatal errors; strings are std's (the value's
//! layout is read here, `str`), and so are a native program's start and end
//! (std/lang/hooks/exit.velt, #2196 M3). Exposes a C ABI documented in
//! docs/internals/contracts/rt_abi.md (sync core) and docs/internals/contracts/rt_abi_async.md
//! (async, std/fs, std/net, std/http, process).

//!
//! Every exported symbol is `#[no_mangle] extern "C"`. Pointer arguments follow the contracts
//! (valid, aligned, non-null unless stated), which is the safety contract of the `unsafe extern "C"`
//! functions below.
#![allow(clippy::missing_safety_doc)]

#[cfg(velt_rt_host)]
pub mod abi_symbols;
pub mod build_profile;
pub mod bytes;
#[cfg(all(debug_assertions, not(velt_rt_host)))]
pub mod debug_alloc;
pub mod freed;
pub mod mem;
pub mod panic;
pub mod str;

pub use crate::str::VeltStr;

/// The allocator under everything (mimalloc unless built without the `mimalloc` feature). In
/// `velt_rt_host` the global allocator is `velt`'s own (veltc `lib.rs`), the same mimalloc.
#[cfg(all(feature = "mimalloc", not(velt_rt_host)))]
type InnerAlloc = mimalloc::MiMalloc;
#[cfg(all(not(feature = "mimalloc"), not(velt_rt_host)))]
type InnerAlloc = std::alloc::System;

#[cfg(all(not(debug_assertions), not(velt_rt_host)))]
#[global_allocator]
static GLOBAL: InnerAlloc = InnerAlloc {};

// The debug runtime linked into programs can check every allocation (`VELT_RT_DEBUG_ALLOC=1`).
#[cfg(all(debug_assertions, not(velt_rt_host)))]
#[global_allocator]
static GLOBAL: debug_alloc::DebugAlloc<InnerAlloc> =
    debug_alloc::DebugAlloc::new(InnerAlloc {}, &GLOBAL_QUARANTINE);

#[cfg(all(debug_assertions, not(velt_rt_host)))]
static GLOBAL_QUARANTINE: debug_alloc::Quarantine = debug_alloc::Quarantine::new();

/// Helpers of the unit tests, under tests/abi/, compiled into the unit-test binary.
#[cfg(test)]
#[path = "../tests/abi/mod.rs"]
mod abi_tests;
