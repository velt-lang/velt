//! One common error type in place of inferred sets (#7066): `rule,types,rules` below, the default. While
//! it is being finished, `VELT_COMMON_ERRORS` gives other parts of it, a list of `fns` (function types written without `throws`), `promises` (promise types written without an
//! error type), `catch` (a `catch` variable that is read) and `unknown` (`unknown` instead of `any`).

use std::sync::OnceLock;

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{DeclaredThrows, ThrowSrc};
use crate::hir::{DefId, TyId, TyKind};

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
        // (Set to nothing: the inferred sets, which std as it is now doesn't compile with.)
        let v = std::env::var("VELT_COMMON_ERRORS").unwrap_or_else(|_| "rule,types,rules".into());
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

/// The functions whose callers take no error (`hir::Program::ends_uncaught`).
pub(crate) fn ends_uncaught(cx: &Ctx) -> Vec<DefId> {
    if !common().types {
        return vec![];
    }
    // By units, a function of std's that is in the program has its definition read by now.
    (cx.defs.iter_read())
        .filter(|(_, def)| matches!(def, Some(crate::hir::Def::Fn(_))))
        .map(|(i, _)| DefId(i as u32))
        // One the program doesn't reach is a stub nothing lowers: its record isn't read.
        .filter(|&d| crate::body::lazy_std::walks(cx, d))
        .filter(|&d| {
            let by_c = |t: DeclaredThrows| t.by_c;
            cx.try_fn(d).is_some_and(|f| {
                f.declared_throws.is_some_and(by_c) || crate::hooks::cannot_throw(cx, d)
            })
        })
        .collect()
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
        true => cx.prelude_fn(HOOKS[ix::thrown_error].qualified()),
        false => None,
    }
}

/// `thrownInside`, in a program that has it.
pub(crate) fn thrown_inside(cx: &Ctx) -> Option<crate::hir::DefId> {
    use velt_common::std_hooks::{hook_index as ix, HOOKS};
    match common().rules {
        true => cx.prelude_fn(HOOKS[ix::thrown_inside].qualified()),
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
    /// program there; what it certainly throws is reported ([`Self::clause_broken`]).
    pub(crate) fn called_by_c(&mut self, d: DefId, span: crate::Span) {
        let never = self.ty.never;
        let clause = self.fn_info(d).declared_throws;
        // One written `throws never` too, whose type says no more than any other's.
        if common().types && clause.is_none_or(|t| t.written == Some(never)) {
            self.fn_info_mut(d).declared_throws = Some(DeclaredThrows {
                ty: None,
                span: clause.map_or(span, |t| t.span),
                from_body: false,
                written: None,
                by_c: true,
            });
        }
    }

    /// With `sets`: what the body of `d` throws beside what calls through values may (the common
    /// type): its own `throw`s and those of the functions it calls, up to their written clauses.
    pub(crate) fn certain_error(&mut self, d: DefId) -> Option<TyId> {
        let srcs = self.fn_info(d).throw_srcs.clone();
        self.certain_of(&srcs, &mut FxHashSet::from_iter([d]))
    }

    fn certain_of(&mut self, srcs: &[ThrowSrc], seen: &mut FxHashSet<DefId>) -> Option<TyId> {
        let (common, never) = (self.common_error(), self.ty.never);
        let mut certain = None;
        for s in srcs {
            let t = match s {
                ThrowSrc::Direct(t, _) => Some(*t).filter(|t| Some(*t) != common),
                // A `throw new Error(...)` (`own_clauses::mark`).
                ThrowSrc::Through(t, _) if *t == never => common,
                ThrowSrc::Call(g, targs, _) => {
                    let said = self.try_fn(*g).and_then(|f| f.declared_throws);
                    // One opened with its type or its promise's: its body says.
                    let opened = |t: &DeclaredThrows| t.written.is_none() && t.ty == common;
                    let said = said.filter(|t| !t.from_body && !(common.is_some() && opened(t)));
                    let t = match said {
                        Some(t) => t.written.or(t.ty),
                        None if self.try_fn(*g).is_some() && seen.insert(*g) => {
                            self.note_errors_asked(*g);
                            let own = self.fn_info(*g).throw_srcs.clone();
                            self.certain_of(&own, seen)
                        }
                        None => None,
                    };
                    // A type argument may be the common type, which says nothing.
                    let given = t.map(|t| self.subst(t, targs));
                    given.filter(|g| Some(*g) == t || Some(*g) != common)
                }
                ThrowSrc::Defaults(c, args, at) if seen.insert(*c) => {
                    let own = super::defaults_srcs(self, *c, args, *at);
                    self.certain_of(&own, seen)
                }
                _ => None,
            };
            certain = self.join_errors(certain, t);
        }
        certain
    }

    /// With `types`: is all that is known of what `d` throws that a call through a value may?
    pub(crate) fn throws_unsaid(&self, d: DefId) -> bool {
        common().types && !self.says_error(d, &mut FxHashSet::default())
    }

    /// Does `d` throw an error that its body, or one of a function it calls by name, shows?
    fn says_error(&self, d: DefId, seen: &mut FxHashSet<DefId>) -> bool {
        let Some(f) = self.try_fn(d).filter(|_| seen.insert(d)) else {
            return false;
        };
        f.throw_srcs.iter().any(|s| match s {
            ThrowSrc::Direct(t, _) => !self.no_errors(*t),
            ThrowSrc::Through(t, _) => *t == self.ty.never,
            ThrowSrc::Call(g, ..) => self.says_error(*g, seen),
            _ => false,
        })
    }

    /// `hir::Program::named_errors`: nothing by units, where it would read every record of std's unit
    /// for what no build asks.
    pub(crate) fn hook_errors(&mut self) -> rustc_hash::FxHashMap<DefId, TyId> {
        if !common().types || self.lazy.on || self.units_stage == crate::units::Stage::App {
            return Default::default();
        }
        let hooks: FxHashSet<&str> = (velt_common::std_hooks::HOOKS.iter())
            .map(|h| h.qualified())
            .collect();
        let fns: Vec<DefId> = (0..self.info.len() as u32)
            .map(DefId)
            .filter(|d| {
                self.try_fn(*d)
                    .is_some_and(|f| hooks.contains(f.name.as_str()))
            })
            .collect();
        (fns.into_iter())
            .filter_map(|d| {
                // What its clause says, as a caller by name reads it.
                let said = self.fn_info(d).declared_throws.filter(|t| !t.from_body);
                let t = match said.and_then(|t| t.written) {
                    Some(t) => Some(t),
                    None => self.certain_error(d),
                };
                Some((d, self.canon_error(t)?))
            })
            .collect()
    }

    /// With `types`: does one of `srcs` call a function value whose body isn't known there, itself or
    /// through the functions it calls by name (up to their written clauses)?
    fn calls_unknown(&mut self, srcs: &[ThrowSrc], seen: &mut FxHashSet<DefId>) -> bool {
        srcs.iter().any(|s| {
            let of = match s {
                ThrowSrc::Direct(t, _) => return self.common_error() == Some(*t),
                ThrowSrc::Through(t, _) => return *t != self.ty.never,
                ThrowSrc::AnyCall(_) | ThrowSrc::Indirect(..) => return true,
                ThrowSrc::Call(g, ..) => vec![*g],
                ThrowSrc::Slot { iface, slot, .. } => {
                    let groups = self.throw_groups();
                    let group = groups.slot_group(*iface, *slot);
                    group.map_or(vec![], |g| groups.list[g].members.clone())
                }
                ThrowSrc::Defaults(c, args, at) => {
                    let own = match seen.insert(*c) {
                        true => super::defaults_srcs(self, *c, args, *at),
                        false => vec![],
                    };
                    return self.calls_unknown(&own, seen);
                }
            };
            of.into_iter().any(|g| {
                self.note_errors_asked(g);
                let Some(f) = self.try_fn(g) else {
                    return false;
                };
                let never = f
                    .declared_throws
                    .is_some_and(|t| !t.from_body && t.ty.is_none());
                let own = f.throw_srcs.clone();
                !never && seen.insert(g) && self.calls_unknown(&own, seen)
            })
        })
    }

    /// Does the error type `t` of a function type say that nothing is thrown, or, with `types`,
    /// nothing at all?
    pub(crate) fn no_errors(&self, t: TyId) -> bool {
        t == self.ty.never || self.ty.table.one_error == Some(t)
    }

    /// The errors of a generic function type that says `t`: the common type with `types`.
    pub(crate) fn generic_errors(&mut self, t: Option<TyId>) -> Option<TyId> {
        match common().types {
            true => self.common_error(),
            false => t,
        }
    }

    /// With `types`: a function type says nothing of errors, so `throws never` written in one, which a
    /// value of the type was checked against, is refused rather than ignored.
    pub(super) fn no_never_type(&mut self, err: Option<TyId>, at: Option<crate::Span>) {
        let (true, Some(e), Some(at)) = (common().types, err, at) else {
            return;
        };
        if e == self.ty.never {
            self.error(
                velt_common::Diagnostic::error("a function type can't say `throws never`", at)
                    .with_note("any function of these parameters and result may be stored in it, also one that throws: leave the clause out, and call the function in a `try` where nothing may leave"),
            );
        }
    }

    /// With `types`: the error that the body of `d`, which has the clause `decl`, throws and the
    /// clause as written doesn't allow. A clause that says it throws nothing allows no call through
    /// a function value that may throw (`throws` is all the errors `d` may throw).
    pub(super) fn clause_broken(
        &mut self,
        d: DefId,
        decl: DeclaredThrows,
        throws: Option<TyId>,
    ) -> Option<TyId> {
        let allowed = decl.written.or(decl.ty);
        let certain = self.certain_error(d);
        if let Some(m) = self.error_outside(allowed, certain) {
            return Some(m);
        }
        let srcs = match allowed.is_none() && !decl.by_c {
            true => self.fn_info(d).throw_srcs.clone(),
            false => return None,
        };
        match self.calls_unknown(&srcs, &mut FxHashSet::from_iter([d])) {
            true => self.error_outside(None, throws),
            false => None,
        }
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
