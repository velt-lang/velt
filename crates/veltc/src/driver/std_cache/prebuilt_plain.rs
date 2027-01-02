//! The plain and the full object of WebAssembly's executor (velt_common `std_hooks/prebuilt_plain.rs`),
//! both in the file the cache or the toolchain has (`prebuilt_pair::join`, the plain one first). Which
//! one a program links follows from the hooks it calls once it is lowered, so from the program alone.
//! Its facts are then the object's: what notes one is a hook, or calls one beside (`FULL_ONLY`).

use velt_common::std_hooks::{prebuilt, Hook};
use velt_vir::vir;

/// Which of the two objects of WebAssembly's executor a world is for; any other has the full one
/// alone.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Version {
    /// For a program without the facts of `prebuilt::PLAIN_WITHOUT`: without the hooks that bring one.
    Plain,
    /// For any program.
    Full,
}

impl Version {
    pub fn has(self, h: &Hook) -> bool {
        self == Version::Full || prebuilt::in_plain(h)
    }

    pub fn without(self, fact: &str) -> bool {
        self == Version::Plain && prebuilt::PLAIN_WITHOUT.contains(&fact)
    }

    /// What the functions of `world` note of a program, for [`Version::holds`].
    pub fn notes(self, world: &velt_sema::hir::Program) -> Vec<(String, String)> {
        match self {
            Version::Plain => velt_sema::entries::facts(world).0,
            Version::Full => vec![],
        }
    }

    /// `Err` where `program`, the world of this version as lowered, has the code of a function that
    /// notes a fact it is without (`noted`: [`Version::notes`]): a program could then call the
    /// hook that reaches it and link an object that leaves the work out.
    pub fn holds(self, program: &vir::Program, noted: &[(String, String)]) -> Result<(), String> {
        let has = super::prebuilt::entries::noted_in(program, noted);
        match has.iter().find(|f| self.without(f)) {
            Some(fact) => Err(format!(
                "a hook of the plain object notes `{fact}`: add it to `FULL_ONLY`"
            )),
            None => Ok(()),
        }
    }
}

/// Does `program`, for WebAssembly, call a hook only the executor's full object has
/// (`prebuilt::in_plain`)?
pub(super) fn needs_full(program: &vir::Program) -> bool {
    (prebuilt::of_object(prebuilt::EXECUTOR, true, true))
        .filter(|(_, h)| !prebuilt::in_plain(h))
        .map(|(_, h)| prebuilt::symbol(h))
        .any(|s| program.externs.iter().any(|e| e.symbol == s))
}
