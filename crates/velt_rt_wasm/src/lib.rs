//! Velt runtime for WebAssembly (`wasm32-wasip1` under wasmtime & co., `wasm32-unknown-unknown`
//! in the browser): the C ABI of docs/internals/contracts/rt_abi.md + rt_abi_async.md for
//! single-threaded programs. Programs link `libvelt_rt_wasm.a` built for their target (see
//! velt_link).
//!
//! Two kinds of modules:
//! - **shared with velt_rt**, compiled from `crates/velt_rt/src` (`#[path]`): memory, which a JS
//!   host's programs allocate with (WASI's use wasi-libc's `malloc`).
//! - **own**: `platform` (host services per target) and `panic` (the allocator's failures;
//!   stdout, stderr and the exit are std's). Every function has exactly the signature
//!   `std/*.velt` declares (WebAssembly links only exact matches;
//!   crates/velt_rt/tests/std_externs.rs checks both runtimes).
//!
//! The entry is the program's: the LLVM backend gives `velt_main` the name a module's start calls.
//!
//! No executor here: programs run their tasks on std's (std/lang/hooks/sched.velt, #3905), on
//! WASI's one thread or in the turns a JS host drives. Not provided: TCP, the HTTP server and
//! child processes (programs using them fail to link, with a note), nor files: velt/fs is std's,
//! over wasi-libc under WASI (std/fs/fd/wasi.velt, std/fs/paths/wasi.velt). velt/net's operations,
//! which the `fetch` client (Velt code) reaches, fail with `ENOTSUP` in std (std/net/rt_none.velt), so
//! programs that only build `Response`s run.
#![allow(clippy::missing_safety_doc)]

#[path = "../../velt_rt/src/bytes.rs"]
pub mod bytes;
#[path = "../../velt_rt/src/mem.rs"]
pub mod mem;
pub mod panic;
pub mod platform;
