//! Which builds allocate with a C allocator directly, through std's hooks
//! (`velt_vir::LowerOptions::heap_hooks`, std/lang/hooks/heap.velt, #2196), rather than through
//! the runtime's allocator (`velt_rt_alloc`/`velt_rt_free`).
//!
//! Every wasm32-wasip1 build, debug or release: wasi-libc's `malloc`, which velt_rt_wasm's Rust
//! allocates through too, and whose runtime neither checks nor counts blocks.
//!
//! Every build for a native target, debug or release, over mimalloc, and `velt dev`'s JIT in a
//! debug `velt`, which links a debug runtime. A build that links a debug runtime compiles std's
//! checking variant (`#heap-c`'s `debug-runtime`,
//! std/lang/hooks/heap_check.velt), which checks and counts every block when the program runs
//! with `VELT_RT_DEBUG_ALLOC=1` or `VELT_RC_STATS=1`, as the runtime's allocator did. Not:
//! - under the JIT in a release `velt`, which counts nothing: the hooks as Cranelift compiles
//!   them cost more per allocation than the call of the runtime's allocator, the same mimalloc;
//! - on a JS host (`wasm32-unknown-unknown`), whose runtime keeps its own;
//! - with a runtime built without the `mimalloc` feature, which has no `mi_*` functions to link;
//! - when the runtime's symbol index can't be read (no runtime found, not an archive; a file
//!   that stays unreadable, after the reader's tries, also prints a warning).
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
        return decide_jit(crate::driver::debug_runtime(true), env);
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
        let p = velt_link::find_runtime_lib(target).ok().and_then(|lib| {
            let profile = velt_link::read_runtime_lib_profile(&lib);
            readable(profile, |e| {
                crate::style::warning(&format!(
                    "could not read the runtime library {} ({e}): this build allocates through \
                     the runtime's functions instead of std's heap hooks",
                    lib.display()
                ))
            })
        });
        known.push((target.to_string(), p));
        p
    };
    decide(env, runtime)
}

/// The profile read, or none when the runtime library found couldn't be read (after
/// `read_runtime_lib_profile`'s tries): then `warn` says so, since the build gets other code than
/// with a runtime it reads.
fn readable(
    profile: std::io::Result<Option<RuntimeProfile>>,
    warn: impl FnOnce(&std::io::Error),
) -> Option<RuntimeProfile> {
    profile.unwrap_or_else(|e| {
        warn(&e);
        None
    })
}

/// How the prebuilt objects (std_cache/prebuilt.rs) of a build allocate ([`prebuilt_heap`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectHeap {
    /// Through the runtime's allocator (`velt_rt_alloc`): WebAssembly's objects, and a native
    /// build's without the hooks (`VELT_HEAP_HOOKS=0`, a runtime without mimalloc).
    Runtime,
    /// Through std's heap hooks, as the program does: mimalloc directly.
    Hooks,
    /// Through std's checking allocator (heap_check.velt), as a program that links a debug runtime
    /// does, and `velt dev`'s in a debug `velt`: their blocks are the program's to check, count and
    /// free (the counters and the quarantine are the process static `HEAP_CHECK`'s; `velt dev`'s
    /// library imports its word from `velt`).
    Checks,
}

/// How the prebuilt objects of a build for `target` (`release` or not, `jit` for `velt dev`'s)
/// allocate: as the program does wherever it allocates through std's hooks, so such a build's
/// code, the objects' included, never calls the runtime's allocator; WebAssembly's objects keep
/// the runtime's, and so do those of `velt dev` in a release `velt`.
pub(super) fn prebuilt_heap(release: bool, jit: bool, target: &str) -> ObjectHeap {
    let wasm = velt_codegen_llvm::is_wasm(target);
    // The program's hooks are asked for only where the objects may use them.
    let hooks = || heap_hooks(release, jit, target);
    object_heap(wasm, hooks, crate::driver::debug_runtime(jit))
}

/// [`prebuilt_heap`]: `runtime_only` for WebAssembly, `hooks` whether the program
/// allocates through std's hooks, `debug_runtime` whether it links a debug runtime.
fn object_heap(
    runtime_only: bool,
    hooks: impl FnOnce() -> bool,
    debug_runtime: bool,
) -> ObjectHeap {
    if runtime_only || !hooks() {
        ObjectHeap::Runtime
    } else if debug_runtime {
        ObjectHeap::Checks
    } else {
        ObjectHeap::Hooks
    }
}

/// [`heap_hooks`] under the JIT (a native target): in a debug `velt` (`debug`), for std's checking
/// allocator, unless `VELT_HEAP_HOOKS=0`.
fn decide_jit(debug: bool, env: impl Fn(&str) -> Option<OsString>) -> bool {
    debug && env("VELT_HEAP_HOOKS").is_none_or(|v| v != "0")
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

    /// The prebuilt objects allocate as the program does: through std's hooks with a release
    /// runtime, its checking allocator with a debug one, and the runtime's allocator only where
    /// the program does too (no hooks) and on WebAssembly. `velt dev`'s objects allocate as its
    /// programs do: through std's checking allocator in a debug `velt`, else the runtime's.
    #[test]
    fn the_objects_allocate_as_the_program_does() {
        use ObjectHeap::*;
        if std::env::var_os("VELT_HEAP_HOOKS").is_none() {
            let jit = prebuilt_heap(false, true, "x86_64-unknown-linux-gnu");
            let debug = crate::driver::debug_runtime(true);
            assert_eq!(jit, if debug { Checks } else { Runtime });
        }
        assert_eq!(object_heap(false, || true, false), Hooks);
        assert_eq!(object_heap(false, || true, true), Checks);
        assert_eq!(object_heap(false, || false, false), Runtime);
        assert_eq!(object_heap(false, || false, true), Runtime);
        for debug in [false, true] {
            assert_eq!(object_heap(true, || true, debug), Runtime);
        }
    }

    /// A runtime library that stays unreadable gives no hooks, and says so; a profile read, or a
    /// file that is no archive, says nothing.
    #[test]
    fn an_unreadable_runtime_warns() {
        let mut warned = vec![];
        let held = Err(std::io::Error::from_raw_os_error(32));
        assert_eq!(readable(held, |e| warned.push(e.to_string())), None);
        assert_eq!(warned.len(), 1);
        let p = RuntimeProfile {
            debug: false,
            mimalloc: true,
        };
        assert_eq!(
            readable(Ok(Some(p)), |_| warned.push("read".into())),
            Some(p)
        );
        assert_eq!(readable(Ok(None), |_| warned.push("none".into())), None);
        assert_eq!(warned.len(), 1);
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
        assert!(decide_jit(true, env(&[])));
        assert!(decide_jit(true, env(&[("VELT_RT_DEBUG_ALLOC", "1")])));
        assert!(!decide_jit(true, env(&[("VELT_HEAP_HOOKS", "0")])));
        // A release `velt`: the runtime's allocator.
        assert!(!decide_jit(false, env(&[])));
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
