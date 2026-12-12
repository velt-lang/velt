//! Nothing: a WebAssembly program (`wasm32-wasip1` under wasmtime & co., `wasm32-unknown-unknown`
//! in the browser) runs on std and wasi-libc, and the LLVM backend gives its `velt_main` the name
//! a module's start calls. velt_link still links this library, whose compiler_builtins define what
//! LLVM calls and wasi-libc lacks (`__multi3`). The JS glue is in `js/`.
