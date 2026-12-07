//! Which builds allocate with a C allocator directly, through std's hooks
//! (`velt_vir::LowerOptions::heap_hooks`, std/lang/hooks/heap.velt, #2196), rather than through
//! the runtime's allocator (`velt_rt_alloc`/`velt_rt_free`).
//!
//! Every wasm32-wasip1 build, debug or release: wasi-libc's `malloc`, which velt_rt_wasm's Rust
//! allocates through too, and whose runtime neither checks nor counts blocks.
//!
//! Every build for a native target, debug or release, and `velt dev`'s JIT, over mimalloc. A build that links a debug
//! runtime compiles std's checking variant (`#heap-c`'s `debug-runtime`,
//! std/lang/hooks/heap_check.velt), which checks and counts every block when the program runs
//! with `VELT_RT_DEBUG_ALLOC=1` or `VELT_RC_STATS=1`, as the runtime's allocator did. Not:
//! - on a JS host (`wasm32-unknown-unknown`), whose runtime keeps its own;
//! - with a runtime built without the `mimalloc` feature, which has no `mi_*` functions to link;
//! - when the runtime's symbol index can't be read (no runtime found, not an archive).
//!
//! `VELT_HEAP_HOOKS=0` turns them off: the program then allocates through the runtime, and no
//! block is checked or counted by std.

use std::ffi::OsString;

use velt_link::RuntimeProfile;

/// Whether a build lowers with std's heap hooks; `release` for a release build, `jit` for the JIT,
/// `target` the target triple.
pub(super) fn heap_hooks(release: bool, jit: bool, target: &str) -> bool {
    let env = |name: &str| std::env::var_os(name);
    if velt_codegen_llvm::is_wasm(target) {
        return !jit && decide_wasm(target, env);
    }
    // The JIT links `velt`'s own runtime, which has mimalloc (`velt`'s global allocator), and
    // takes the `mi_*` functions from `velt` (dev/process_statics.rs).
    if jit {
        return decide_jit(env);
    }
    // A debug build of `velt`'s own runtime reads no symbol index (a few MB, read once per
    // process otherwise): a toolchain's runtimes, and a checkout's (cargo's default features),
    // have mimalloc. A runtime `$VELT_RT_LIB` names, and a release build's, are looked at.
    let named = env("VELT_RT_LIB").is_some_and(|l| !l.is_empty());
    if !release && !named {
        return decide(env, || {
            Some(RuntimeProfile {
                debug: cfg!(debug_assertions),
                mimalloc: true,
            })
        });
    }
    // Per target: the runtime is found by it.
    type Profiles = std::sync::Mutex<Vec<(String, Option<RuntimeProfile>)>>;
    static PROFILES: Profiles = std::sync::Mutex::new(Vec::new());
    let runtime = || {
        let mut known = PROFILES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, p)) = known.iter().find(|(t, _)| t == target) {
            return *p;
        }
        let p = velt_link::find_runtime_lib(target)
            .ok()
            .and_then(|lib| velt_link::runtime_lib_profile(&lib));
        known.push((target.to_string(), p));
        p
    };
    decide(env, runtime)
}

/// Do the prebuilt objects (std_cache/prebuilt.rs) of a build for `target` (`release` or not,
/// `jit` for `velt dev`'s) allocate through std's checking allocator (heap_check.velt), as a
/// program that links a debug runtime does: their blocks are the program's to check, count and
/// free (the counters and the quarantine are the process static `HEAP_CHECK`'s; `velt dev`'s
/// library imports its word from `velt`). Those of a release runtime call the runtime's
/// allocator, which a release build's hooks free too (one mimalloc).
pub(super) fn prebuilt_checks(release: bool, jit: bool, target: &str) -> bool {
    !velt_codegen_llvm::is_wasm(target)
        && crate::driver::debug_runtime(jit)
        && heap_hooks(release, jit, target)
}

/// [`heap_hooks`] under the JIT (a native target): unless `VELT_HEAP_HOOKS=0`.
fn decide_jit(env: impl Fn(&str) -> Option<OsString>) -> bool {
    env("VELT_HEAP_HOOKS").is_none_or(|v| v != "0")
}

/// [`heap_hooks`] for a WebAssembly build: WASI's, unless `VELT_HEAP_HOOKS=0`.
fn decide_wasm(target: &str, env: impl Fn(&str) -> Option<OsString>) -> bool {
    target.contains("-wasi") && env("VELT_HEAP_HOOKS").is_none_or(|v| v != "0")
}

/// [`heap_hooks`] for a native build: `env` reads a variable, `runtime` the profile of the
/// runtime library the build links.
fn decide(
    env: impl Fn(&str) -> Option<OsString>,
    runtime: impl FnOnce() -> Option<RuntimeProfile>,
) -> bool {
    if env("VELT_HEAP_HOOKS").is_some_and(|v| v == "0") {
        return false;
    }
    runtime().is_some_and(|p| p.mimalloc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(vars: &[(&str, &str)], runtime: Option<(bool, bool)>) -> bool {
        let env = |name: &str| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| OsString::from(v))
        };
        let runtime = runtime.map(|(debug, mimalloc)| RuntimeProfile { debug, mimalloc });
        decide(env, || runtime)
    }

    #[test]
    fn a_runtime_with_mimalloc_release_or_debug() {
        assert!(with(&[], Some((false, true))));
        // A debug runtime: std's checking variant checks and counts the blocks.
        assert!(with(&[], Some((true, true))));
        // No `mi_*` functions to link (built without the `mimalloc` feature), release or debug.
        assert!(!with(&[], Some((false, false))));
        assert!(!with(&[], Some((true, false))));
        // A runtime that can't be read.
        assert!(!with(&[], None));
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
        assert!(!heap_hooks(true, true, "wasm32-wasip1"));
    }

    /// `velt dev`'s programs allocate through std's hooks, over `velt`'s own mimalloc.
    #[test]
    fn the_jit_unless_heap_hooks_0() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                vars.iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        assert!(decide_jit(env(&[])));
        assert!(decide_jit(env(&[("VELT_RT_DEBUG_ALLOC", "1")])));
        assert!(!decide_jit(env(&[("VELT_HEAP_HOOKS", "0")])));
    }

    #[test]
    fn only_heap_hooks_0_turns_them_off() {
        for runtime in [Some((false, true)), Some((true, true))] {
            assert!(!with(&[("VELT_HEAP_HOOKS", "0")], runtime));
            // The checks and counts are asked for when the program runs, not at build time.
            assert!(with(&[("VELT_RC_STATS", "1")], runtime));
            assert!(with(&[("VELT_RT_DEBUG_ALLOC", "1")], runtime));
        }
    }

    /// A program `velt dev` compiles calls none of the runtime's allocator functions: its blocks
    /// come from std's hooks over mimalloc (the hooks' own calls of `mi_*`).
    #[test]
    fn a_jit_program_calls_no_runtime_allocator() {
        use velt_vir::vir::{Callee, Terminator};
        let source = "class P {\n  constructor(public x: number) {}\n}\nfunction main() {\n  \
                      const a: P[] = [];\n  for (let i = 0; i < 3; i++) a.push(new P(i));\n  \
                      console.log(a.length);\n}\n";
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
