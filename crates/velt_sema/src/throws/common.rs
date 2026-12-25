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
    /// With `catch`: only where the `try` calls through a value (rule 1 of #7066); what functions called
    /// by name throw is exact, but for one still being checked.
    pub by_value: bool,
    /// What a type written without errors throws is nothing or the common type, solved after the
    /// bodies (`throws::vars`): no body reads which, a `catch` takes the common type.
    pub sets: bool,
    unknown: bool,
    /// The common type is the class `Error`.
    error: bool,
}

/// What `rule` stands for: rule 1 of #7066.
const RULE: [&str; 5] = ["catch", "keep", "anycalls", "byvalue", "sets"];

pub(crate) fn common() -> Common {
    static C: OnceLock<Common> = OnceLock::new();
    *C.get_or_init(|| {
        let v = std::env::var("VELT_COMMON_ERRORS").unwrap_or_default();
        let has = |n: &str| {
            v.split(',')
                .any(|x| x == n || x == "rule" && RULE.contains(&n))
        };
        Common {
            fns: has("fns"),
            promises: has("promises"),
            catch: has("catch"),
            keep: has("keep"),
            unknown: has("unknown"),
            error: has("error"),
            anycalls: has("anycalls"),
            nonparam: has("nonparam"),
            by_value: has("byvalue"),
            sets: has("sets"),
        }
    })
}

thread_local! {
    /// What a function whose body is being checked throws was asked (its errors aren't known yet).
    static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn note_open() {
    OPEN.with(|o| o.set(true));
}

/// What `now` gives, and whether it asked for the errors of a function being checked.
pub(crate) fn asks_open<R>(now: impl FnOnce() -> R) -> (R, bool) {
    let before = OPEN.with(|o| o.replace(false));
    let r = now();
    let asked = OPEN.with(|o| o.replace(before));
    (r, asked)
}

fn common_sets() -> bool {
    common().sets
}

impl crate::body::FnCx<'_, '_> {
    /// Notes that the call at `span` goes through a function value of type `f` (`ThrowSrc::Through`).
    pub(crate) fn throw_through(&mut self, f: TyId, span: crate::Span) {
        if common_sets() {
            self.throw_src(crate::defs::ThrowSrc::Through(f, span));
        }
    }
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

    /// Does one of `srcs` call through a function value, an interface or an `any`, or a function whose
    /// body is being checked (its errors aren't known yet)?
    pub(crate) fn calls_by_value(&mut self, srcs: &[crate::defs::ThrowSrc]) -> bool {
        use crate::defs::ThrowSrc;
        let Some(common) = self.common_error() else {
            return false;
        };
        let direct = srcs.iter().any(|s| match s {
            ThrowSrc::Direct(t, _) => self.mentions_err_var(*t),
            ThrowSrc::AnyCall(_) | ThrowSrc::Indirect(..) | ThrowSrc::Through(..) => true,
            ThrowSrc::Slot { iface, slot, .. } => super::slot_clause(self, *iface, *slot).is_none(),
            _ => false,
        });
        if direct {
            return true;
        }
        let (t, open) = asks_open(|| super::srcs_now(self, srcs));
        open || t.is_some_and(|t| {
            t == common || self.mentions_err_var(t) || self.error_members(t).contains(&common)
        })
    }

    /// With `sets`: is all that `have` holds outside of `want` the common type, or a variable that may
    /// hold it?
    pub(crate) fn only_common_outside(&mut self, have: Option<TyId>, want: Option<TyId>) -> bool {
        let (Some(common), Some(have)) = (self.common_error(), have) else {
            return false;
        };
        let known = want.map_or(vec![], |t| self.error_members(t));
        common_sets()
            && !known.is_empty()
            && (self.error_members(have).into_iter())
                .all(|m| m == common || self.is_err_var(m) || known.contains(&m))
    }

    /// With `sets`: what stands for `members` when they reach the site at `s`.
    pub(super) fn common_member(
        &mut self,
        s: crate::Span,
        members: &[super::fn_types::Portable],
    ) -> Option<super::fn_types::Portable> {
        if !common_sets() || members.is_empty() || self.fn_sites.let_key(s).is_some() {
            return None;
        }
        let t = self.common_error()?;
        self.port_type(t)
    }

    pub(crate) fn is_common_error(&mut self, t: TyId) -> bool {
        self.common_error() == Some(t)
    }

    /// Is `module` one the program's author wrote?
    pub(crate) fn common_module(&self, module: usize) -> bool {
        !self.is_generated_module(module) && self.scopes.get(module).is_some_and(|s| !s.is_std)
    }
}
