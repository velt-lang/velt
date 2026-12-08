//! Which builds allocate with a C allocator directly, through std's hooks
//! (`velt_vir::LowerOptions::heap_hooks`, std/lang/hooks/heap.velt, #2196), rather than through
//! the runtime's allocator (`velt_rt_alloc`/`velt_rt_free`).
//!
//! Every wasm32-wasip1 build, debug or release: wasi-libc's `malloc`, which velt_rt_wasm's Rust
//! allocates through too, and whose runtime neither checks nor counts blocks.
//!
//! Release builds for native targets that link a release runtime with mimalloc in it. Not:
//! - under the JIT (`velt dev`) nor on a JS host (`wasm32-unknown-unknown`), whose runtimes keep
//!   their own;
//! - with a debug runtime (what a `velt` built by cargo links, or `$VELT_RT_LIB` names): its
//!   allocator checks and counts every block when the program runs with `VELT_RT_DEBUG_ALLOC=1`
//!   or `VELT_RC_STATS=1` (`debug_alloc.rs`), wrapping Rust's global allocator, so a block from
//!   mimalloc directly would reach it without its header, and its counts would leave it out. The
//!   variables are read when the program runs, so only the runtime tells;
//! - with a runtime built without the `mimalloc` feature, which has no `mi_*` functions to link;
//! - when the runtime's symbol index can't be read (no runtime found, not an archive; a file
//!   that stays unreadable, after the reader's tries, also prints a warning);
//! - when the build itself sets `VELT_RT_DEBUG_ALLOC=1` or `VELT_RC_STATS=1`.
//!
//! `VELT_HEAP_HOOKS=0` turns them off; `VELT_HEAP_HOOKS=1` turns them on with a debug runtime
//! (that has mimalloc), for tests of the hooks themselves, whose programs then must not run with
//! the debug runtime's checks or counts.

use std::ffi::OsString;

use velt_link::RuntimeProfile;

/// Whether a build lowers with std's heap hooks; `jit` for the JIT, `target` the target triple.
pub(super) fn heap_hooks(release: bool, jit: bool, target: &str) -> bool {
    let env = |name: &str| std::env::var_os(name);
    if velt_codegen_llvm::is_wasm(target) {
        return !jit && decide_wasm(target, env);
    }
    if !release || jit {
        return false;
    }
    // Read only for a release build that may use the hooks: the symbol index of a debug runtime
    // is a few MB.
    let runtime = || {
        let lib = velt_link::find_runtime_lib(target).ok()?;
        let profile = velt_link::read_runtime_lib_profile(&lib);
        readable(profile, |e| {
            crate::style::warning(&format!(
                "could not read the runtime library {} ({e}): this release build allocates \
                 through the runtime's functions instead of std's heap hooks",
                lib.display()
            ))
        })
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

/// [`heap_hooks`] for a WebAssembly build: WASI's, unless `VELT_HEAP_HOOKS=0`.
fn decide_wasm(target: &str, env: impl Fn(&str) -> Option<OsString>) -> bool {
    target.contains("-wasi") && env("VELT_HEAP_HOOKS").is_none_or(|v| v != "0")
}

/// [`heap_hooks`] for a native release build: `env` reads a variable, `runtime` the profile of
/// the runtime library the build links.
fn decide(
    env: impl Fn(&str) -> Option<OsString>,
    runtime: impl FnOnce() -> Option<RuntimeProfile>,
) -> bool {
    let is = |name: &str, value: &str| env(name).is_some_and(|v| v == value);
    if is("VELT_HEAP_HOOKS", "0") || is("VELT_RT_DEBUG_ALLOC", "1") || is("VELT_RC_STATS", "1") {
        return false;
    }
    match runtime() {
        Some(p) => p.mimalloc && (!p.debug || is("VELT_HEAP_HOOKS", "1")),
        None => false,
    }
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
    fn a_release_runtime_with_mimalloc_only() {
        let release = Some((false, true));
        assert!(with(&[], release));
        // A debug runtime checks or counts blocks if the program runs with the variables set.
        assert!(!with(&[], Some((true, true))));
        // No `mi_*` functions to link (built without the `mimalloc` feature), release or debug.
        assert!(!with(&[], Some((false, false))));
        assert!(!with(&[("VELT_HEAP_HOOKS", "1")], Some((true, false))));
        // A runtime that can't be read.
        assert!(!with(&[], None));
        assert!(!with(&[("VELT_HEAP_HOOKS", "1")], None));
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
        // Never under the JIT.
        assert!(!heap_hooks(true, true, "wasm32-wasip1"));
    }

    #[test]
    fn the_variables_turn_them_off_or_on_with_a_debug_runtime() {
        let release = Some((false, true));
        assert!(!with(&[("VELT_HEAP_HOOKS", "0")], release));
        assert!(!with(&[("VELT_RC_STATS", "1")], release));
        assert!(!with(&[("VELT_RT_DEBUG_ALLOC", "1")], release));
        assert!(with(&[("VELT_RC_STATS", "0")], release));
        let debug = Some((true, true));
        assert!(with(&[("VELT_HEAP_HOOKS", "1")], debug));
        let counted = [("VELT_HEAP_HOOKS", "1"), ("VELT_RC_STATS", "1")];
        assert!(!with(&counted, debug));
    }
}
