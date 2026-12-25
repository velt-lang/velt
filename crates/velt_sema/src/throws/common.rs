//! Experiment (not for main): one common error type in place of inferred sets, by `VELT_COMMON_ERRORS`, a
//! list of `fns` (function types written without `throws`), `promises` (promise types written without an
//! error type), `catch` (a `catch` variable that is read) and `unknown` (`unknown` instead of `any`).

use std::sync::OnceLock;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

#[derive(Clone, Copy, Default)]
pub(crate) struct Common {
    pub fns: bool,
    pub promises: bool,
    pub catch: bool,
    /// With `catch`: `throw e` throws what the `try` body does, though `e` reads as the common type.
    pub keep: bool,
    /// Calls through `any` throw it by rule, not by whether the program holds a throwing function as `any`.
    pub anycalls: bool,
    /// Function types that are a parameter's type keep their inferred sets.
    pub nonparam: bool,
    unknown: bool,
    /// The common type is the class `Error`.
    error: bool,
}

pub(crate) fn common() -> Common {
    static C: OnceLock<Common> = OnceLock::new();
    *C.get_or_init(|| {
        let v = std::env::var("VELT_COMMON_ERRORS").unwrap_or_default();
        let has = |n: &str| v.split(',').any(|x| x == n);
        Common {
            fns: has("fns"),
            promises: has("promises"),
            catch: has("catch"),
            keep: has("keep"),
            unknown: has("unknown"),
            error: has("error"),
            anycalls: has("anycalls"),
            nonparam: has("nonparam"),
        }
    })
}

impl Ctx<'_> {
    /// The common error type.
    pub(crate) fn common_error(&mut self) -> Option<TyId> {
        if common().error {
            let d = self.prelude_adt("Error")?;
            return Some(self.ty.intern(TyKind::Adt(d, vec![])));
        }
        match common().unknown {
            true => {
                let d = self.any?.unknown;
                Some(self.ty.intern(TyKind::Dyn(d, vec![])))
            }
            false => self.any_type(),
        }
    }

    pub(crate) fn is_common_error(&mut self, t: TyId) -> bool {
        self.common_error() == Some(t)
    }

    /// Is `module` one the program's author wrote?
    pub(crate) fn common_module(&self, module: usize) -> bool {
        !self.is_generated_module(module) && self.scopes.get(module).is_some_and(|s| !s.is_std)
    }
}
