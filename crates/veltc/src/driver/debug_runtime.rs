//! Whether a build links a debug runtime: the `debug-runtime` condition of std's map
//! (`vpm::imports::DEBUG_RUNTIME`, #2196 track K), under which std's string core compiles in what a
//! debug runtime does today (the `VELT_RC_STATS` counters, the invariant checks). It follows the
//! runtime the program runs with, not the build's optimization: `velt build --release` that links
//! a debug runtime keeps its counters and checks.
//!
//! - `$VELT_RT_LIB` names the runtime: its symbol index says (`velt_link::runtime_lib_is_debug`).
//! - Otherwise the runtime is the one next to `velt`: in a checkout, `target/<profile>/`, built
//!   with the same profile as `velt` itself; in an installed toolchain, `lib/`, a release runtime
//!   beside a release `velt`. The JIT's runtime is linked into `velt`. So `velt`'s own profile
//!   tells, and a debug build reads no symbol index (a debug runtime's is a few MB).

use std::ffi::OsString;
use std::path::Path;

/// Whether the program links a debug runtime; `jit` for the `velt dev` JIT, whose runtime is
/// `velt`'s own. Worked out once per process: every load of std asks (sema's demands too), and a
/// named runtime's symbol index is read only the first time.
pub(crate) fn debug_runtime(jit: bool) -> bool {
    static AOT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if jit {
        return cfg!(debug_assertions);
    }
    *AOT.get_or_init(|| {
        let lib = std::env::var_os("VELT_RT_LIB");
        decide(false, lib, cfg!(debug_assertions), |p| {
            velt_link::runtime_lib_is_debug(p)
        })
    })
}

/// [`debug_runtime`] with `$VELT_RT_LIB` as `lib`, `velt`'s own profile as `own_debug` and the
/// symbol index's answer from `index`.
fn decide(
    jit: bool,
    lib: Option<OsString>,
    own_debug: bool,
    index: impl FnOnce(&Path) -> Option<bool>,
) -> bool {
    match lib.filter(|l| !l.is_empty()) {
        Some(l) if !jit => index(Path::new(&l)).unwrap_or(own_debug),
        _ => own_debug,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_runtime_decides_else_velts_own_profile() {
        let none = |_: &Path| -> Option<bool> { panic!("no index read without $VELT_RT_LIB") };
        assert!(decide(false, None, true, none));
        assert!(!decide(false, None, false, none));
        // `--release` with a debug runtime named: its counters and checks stay.
        let lib = || Some(OsString::from("/x/velt_rt.a"));
        assert!(decide(false, lib(), false, |_| Some(true)));
        assert!(!decide(false, lib(), true, |_| Some(false)));
        // An index that can't be read: `velt`'s own profile.
        assert!(decide(false, lib(), true, |_| None));
        // Empty is unset; the JIT runs on `velt`'s runtime whatever is named.
        assert!(!decide(false, Some(OsString::new()), false, none));
        assert!(decide(true, lib(), true, none));
    }
}
