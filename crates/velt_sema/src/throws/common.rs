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
    /// Every function type is given the common type as its errors, whatever is written.
    pub types: bool,
    unknown: bool,
    /// The common type is the class `Error`.
    error: bool,
    /// Only an `Error` is thrown, and `e` is one (`body/expr/thrown_values.rs`).
    pub rules: bool,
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
            error: has("error") || has("rules"),
            rules: has("rules"),
            anycalls: has("anycalls"),
            nonparam: has("nonparam"),
            by_value: has("byvalue"),
            sets: has("sets"),
            types: has("types"),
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

/// The value the operand `x` of a `throw` throws: in `throw thrownError(v)`, which the compiler
/// writes for a `v` that may be no `Error`, `v` as it was.
pub(crate) fn thrown<'e>(cx: &Ctx, x: &'e crate::hir::Expr) -> &'e crate::hir::Expr {
    unwrapped(x, thrown_error(cx))
}

/// `thrownError`, in a program that has it.
pub(crate) fn thrown_error(cx: &Ctx) -> Option<crate::hir::DefId> {
    use velt_common::std_hooks::{hook_index as ix, HOOKS};
    match common().rules {
        true => cx.prelude_fn(&HOOKS[ix::thrown_error].qualified()),
        false => None,
    }
}

/// The argument of `x` where it is a call of `wrap`, else `x`.
pub(crate) fn unwrapped(
    x: &crate::hir::Expr,
    wrap: Option<crate::hir::DefId>,
) -> &crate::hir::Expr {
    use crate::hir::{Callee, ExprKind as E};
    match &x.kind {
        E::Call {
            callee: Callee::Def(d, _),
            args,
        } if wrap == Some(*d) && args.len() == 1 => match &args[0].kind {
            E::ToDyn { expr, .. } => expr,
            _ => &args[0],
        },
        _ => x,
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

    /// What a call through an `any` throws, which may be anything: the `any` itself, or the class
    /// `Error` where every error is one.
    pub(crate) fn any_error(&mut self) -> Option<TyId> {
        match common().error {
            true => self.common_error(),
            false => self.any_type(),
        }
    }

    /// Is `t` the class `Error`, or it or `null`, where that says nothing of what was thrown: every
    /// error is one, a `ThrownValue` with any value in it too?
    pub(crate) fn hides_thrown(&self, t: TyId) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        common().rules
            && matches!(self.ty.kind(t), TyKind::Adt(d, _) if Some(*d) == self.prelude_adt("Error"))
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
            ThrowSrc::Through(t, _) => *t != self.ty.never,
            ThrowSrc::AnyCall(_) | ThrowSrc::Indirect(..) => true,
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

    /// With `types`: gives type parameter `k` the common error type when none of the types `tys` of
    /// the parameters has it but as an error; whether it did.
    pub(crate) fn give_common_error(
        &mut self,
        slot: &mut Option<TyId>,
        tys: &[TyId],
        k: u32,
    ) -> bool {
        let plain = |cx: &mut Self, t: TyId| crate::body::expr::error_slots::occurs_plain(cx, t, k);
        if common().types && !tys.iter().any(|t| plain(self, *t)) {
            *slot = self.common_error();
        }
        slot.is_some()
    }

    /// With `types`: the type `expected` of an argument for a parameter of type `param`, as far as the
    /// expected result (`context`) alone gives it: its errors are left open, as an error type the
    /// result never gives is, so the argument decides the rest.
    pub(crate) fn open_to_context(
        &mut self,
        param: TyId,
        expected: TyId,
        (slots, context): (&[Option<TyId>], &[Option<TyId>]),
    ) -> TyId {
        if !common().types {
            return expected;
        }
        let mut names = vec![];
        crate::types::collect_params(&self.ty, param, &mut names);
        let given = |s: &[Option<TyId>], n: u32| s.get(n as usize).is_some_and(|t| t.is_some());
        match (names.iter()).any(|&n| !given(slots, n) && given(context, n)) {
            true => match self.ty.kind(expected).clone() {
                // What an arrow's parameters are is given, whatever its result may still be.
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest,
                } => {
                    let ret = self.ty.without_error_types(ret);
                    self.ty.intern(TyKind::FnPtr {
                        params,
                        ret,
                        throws,
                        rest,
                    })
                }
                _ => self.ty.without_error_types(expected),
            },
            false => expected,
        }
    }

    /// The types [`Ctx::is_iteration`] and [`Ctx::is_generator_class`] name.
    pub(crate) fn iterator_defs(&self) -> Vec<crate::hir::DefId> {
        (crate::known::SYNC_RESULTS
            .iter()
            .chain(&crate::known::ASYNC_RESULTS))
        .filter_map(|n| self.prelude_iface(n))
        .chain(self.generator_class())
        .chain(self.async_generator_class())
        .collect()
    }

    /// With `types`: `d` is called by C, which takes no error. What it may throw through values ends the
    /// program there; what it certainly throws is reported by the caller of this.
    pub(crate) fn called_by_c(&mut self, d: crate::hir::DefId, span: crate::Span) {
        let never = self.ty.never;
        let clause = self.fn_info(d).declared_throws;
        let written = clause.and_then(|t| t.written);
        if common().types && (clause.is_none() || written == Some(never)) {
            self.fn_info_mut(d).declared_throws = Some(crate::defs::DeclaredThrows {
                ty: None,
                span: clause.map_or(span, |t| t.span),
                from_body: false,
                written,
            });
        }
    }

    /// With `sets`: what `d` throws beside what calls through values may (the common type).
    pub(super) fn certain_error(&mut self, d: crate::hir::DefId) -> Option<TyId> {
        let common = self.common_error();
        let mut certain = None;
        for s in self.fn_info(d).throw_srcs.clone() {
            let t = super::infer::src_final(self, &s).filter(|&t| Some(t) != common);
            certain = self.join_errors(certain, t);
        }
        certain
    }

    /// With `types`: a written clause takes what calls through values throw too, the common type.
    pub(crate) fn open_clause(&mut self, t: Option<TyId>) -> Option<TyId> {
        // `throws never` is checked against the body alone (`throws::own_clauses`).
        let c = common();
        match c.types && (c.rules || t.is_some_and(|t| !self.ty.is_bottom(t))) {
            true => self.common_error(),
            false => t,
        }
    }

    /// With `sets`: what stands for `members` when they reach the site at `s` (with `types` nothing:
    /// a function type says nothing of errors).
    pub(super) fn common_members(
        &mut self,
        s: crate::Span,
        members: &[super::fn_types::Portable],
    ) -> Option<Vec<super::fn_types::Portable>> {
        if common().types {
            return Some(vec![]);
        }
        if !common_sets() || members.is_empty() || self.fn_sites.let_key(s).is_some() {
            return None;
        }
        let t = self.common_error()?;
        self.port_type(t).map(|p| vec![p])
    }

    pub(crate) fn is_common_error(&mut self, t: TyId) -> bool {
        self.common_error() == Some(t)
    }

    /// Is `module` one the program's author wrote?
    pub(crate) fn common_module(&self, module: usize) -> bool {
        !self.is_generated_module(module) && self.scopes.get(module).is_some_and(|s| !s.is_std)
    }
}
