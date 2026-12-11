//! Which builds allocate with a C allocator directly, through std's hooks
//! (`velt_vir::LowerOptions::heap_hooks`, std/lang/hooks/heap.velt, #2196), rather than through
//! the runtime's allocator (`velt_rt_alloc`/`velt_rt_free`).
//!
//! Every wasm32-wasip1 build, debug or release: wasi-libc's `malloc`, which velt_rt_wasm's Rust
//! allocates through too, and whose runtime neither checks nor counts blocks.
//!
//! Every build for a native target, debug or release, over mimalloc (in the archive the program
//! links, crates/velt_support), and `velt dev`'s JIT, over `velt`'s own mimalloc. A debug `velt`'s
//! builds compile std's checking variant (`#heap-c`'s `debug-runtime`,
//! std/lang/hooks/heap_check.velt), which checks and counts every block when the program runs
//! with `VELT_RT_DEBUG_ALLOC=1` or `VELT_RC_STATS=1`. Not on a JS host
//! (`wasm32-unknown-unknown`), whose runtime keeps its own allocator, nor with
//! `VELT_HEAP_HOOKS=0` on wasm32-wasip1.

use std::ffi::OsString;

/// Whether a build for the target triple `target` lowers with std's heap hooks; `jit` for the JIT.
pub(super) fn heap_hooks(jit: bool, target: &str) -> bool {
    match velt_codegen_llvm::is_wasm(target) {
        true => !jit && decide_wasm(target, |name| std::env::var_os(name)),
        false => true,
    }
}

/// How the prebuilt objects (std_cache/prebuilt.rs) of a build allocate ([`prebuilt_heap`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectHeap {
    /// Through the runtime's allocator (`velt_rt_alloc`): WebAssembly's objects.
    Runtime,
    /// Through std's heap hooks, as the program does: mimalloc directly.
    Hooks,
    /// Through std's checking allocator (heap_check.velt), as a debug `velt`'s programs do: their
    /// blocks are the program's to check, count and
    /// free (the counters and the quarantine are the process static `HEAP_CHECK`'s; `velt dev`'s
    /// library imports its word from `velt`).
    Checks,
}

/// How the prebuilt objects of a build for `target` allocate: as its programs do, so no native
/// program's code, the objects' included, calls the runtime's allocator; WebAssembly's objects
/// keep the runtime's.
pub(super) fn prebuilt_heap(target: &str) -> ObjectHeap {
    object_heap(
        velt_codegen_llvm::is_wasm(target),
        crate::driver::debug_runtime(),
    )
}

/// [`prebuilt_heap`]: `wasm` for WebAssembly, `debug_runtime` whether the program has std's debug
/// checks.
fn object_heap(wasm: bool, debug_runtime: bool) -> ObjectHeap {
    match (wasm, debug_runtime) {
        (true, _) => ObjectHeap::Runtime,
        (false, true) => ObjectHeap::Checks,
        (false, false) => ObjectHeap::Hooks,
    }
}

/// [`heap_hooks`] for a WebAssembly build: WASI's, unless `VELT_HEAP_HOOKS=0`.
fn decide_wasm(target: &str, env: impl Fn(&str) -> Option<OsString>) -> bool {
    target.contains("-wasi") && env("VELT_HEAP_HOOKS").is_none_or(|v| v != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_objects_allocate_as_the_program_does() {
        use ObjectHeap::*;
        assert_eq!(object_heap(false, false), Hooks);
        assert_eq!(object_heap(false, true), Checks);
        for debug in [false, true] {
            assert_eq!(object_heap(true, debug), Runtime);
        }
    }

    #[test]
    fn wasi_builds_only_on_webassembly() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                vars.iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        assert!(decide_wasm("wasm32-wasip1", env(&[])));
        assert!(decide_wasm(
            "wasm32-wasip1",
            env(&[("VELT_RT_DEBUG_ALLOC", "1")])
        ));
        assert!(!decide_wasm(
            "wasm32-wasip1",
            env(&[("VELT_HEAP_HOOKS", "0")])
        ));
        assert!(!decide_wasm("wasm32-unknown-unknown", env(&[])));
        // Not under the JIT on WebAssembly (`velt dev` runs natively).
        assert!(!heap_hooks(true, "wasm32-wasip1"));
        // Native builds always, whatever the variable.
        assert!(heap_hooks(false, "x86_64-unknown-linux-gnu"));
        assert!(heap_hooks(true, "aarch64-apple-darwin"));
    }

    /// A program `velt dev` compiles calls none of the runtime's allocator functions: its blocks
    /// come from std's hooks over mimalloc (the hooks' own calls of `mi_*`).
    #[test]
    fn a_jit_program_calls_no_runtime_allocator() {
        let objects = "class P {\n  constructor(public x: number) {}\n}\nfunction main() {\n  \
                       const a: P[] = [];\n  for (let i = 0; i < 3; i++) a.push(new P(i));\n  \
                       console.log(a.length);\n}\n";
        // Its functions have a version for the lock's read mode; the hooks don't.
        let locked = "class Box {\n  items: number[][] = [[1]];\n}\nfunction main() {\n  \
                      const rw = new RwLock(new Box());\n  \
                      console.log(rw.read((b) => b.items.length));\n}\n";
        calls_no_runtime_allocator(objects);
        calls_no_runtime_allocator(locked);
    }

    fn calls_no_runtime_allocator(source: &str) {
        use velt_vir::vir::{Callee, Terminator};
        let opts = crate::driver::BuildOptions {
            input: "main.velt".into(),
            root_source: Some(source.into()),
            ..Default::default()
        };
        let mut sess = crate::driver::Session::new();
        let program = crate::driver::compile_for_jit(&mut sess, &opts)
            .unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()));
        let runtime = ["velt_rt_alloc", "velt_rt_realloc", "velt_rt_free"];
        for f in &program.funcs {
            for b in &f.blocks {
                if let Terminator::Call {
                    callee: Callee::Extern(e),
                    ..
                } = &b.term
                {
                    let symbol = &program.externs[e.0 as usize].symbol;
                    assert!(
                        !runtime.contains(&symbol.as_str()),
                        "{} calls {symbol}",
                        f.symbol
                    );
                }
            }
        }
        assert!(program.externs.iter().any(|e| e.symbol == "mi_malloc"));
    }
}
