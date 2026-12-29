//! The wrappers that the source doesn't show ([`Wrapped`](super::Wrapped)), found by the types
//! while bodies are checked (#6841):
//!
//! ```ts
//! function limited<T extends (...a: any[]) => any>(f: T): T { return cache.get("x"); }
//! class Limited<T extends F> { call: T; constructor(f: T) { this.call = made(f); } }
//! ```
//!
//! A body that converts an `any` to a type naming its type parameter `T` may give back a wrapper as
//! `T`: the parameters of its function (of its class's constructor, for the class's own `T`) that
//! name `T` are marked. So are those of a body that calls a marked function with its own `T`
//! ([`Wraps::passes`]), whatever the call goes through.
//!
//! A call checked before the body that marks its function took the argument's type as it is: in a
//! program whose calls through `any` throw, the program is checked again, knowing the marks
//! (`FnTypeSeeds::wrappers`). A program without such a call is checked once.
//!
//! A type that takes the errors may not fit where the program puts the value (`const fs = [inc];
//! fs.push(limited(inc))`: no written type is there to take them). Such a call gives the argument's
//! type as it is in the next check ([`Ctx::without_wrappers`]), so that only its errors are missed,
//! not those of every call through `any` (`Ctx::without_any_calls`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, TyId};
use crate::types;

/// What stands for the parameter of a function that isn't known: a call through a value.
const ANY_FUNCTION: Span = Span::DUMMY;

/// How many parts of a type are looked at for one that a wrapper's errors were added to.
const MOST_PARTS: usize = 64;

/// What one check finds of the functions that may give back a wrapper, each parameter by its
/// name's span. The marks themselves are in `FnSites::found`.
#[derive(Clone, Default)]
pub(crate) struct Wraps {
    /// The parameters that a call took the argument's type for, as they weren't marked.
    pub(crate) asked: FxHashSet<Span>,
    /// The parameters to mark once the first is.
    pub(crate) passes: FxHashMap<Span, Vec<Span>>,
    /// By function, what its body added: a parameter it marks, and the one that is so because of.
    pub(crate) by: FxHashMap<DefId, Vec<(Span, Option<Span>)>>,
    /// The calls whose result took the errors of a wrapper, and the type that has them.
    pub(crate) widened: Vec<(Span, TyId)>,
    /// Those of them a value of which didn't fit where it goes.
    pub(crate) refused: FxHashSet<Span>,
}

impl Ctx<'_> {
    /// `param`, or what stands for it when it is no parameter of the program's functions.
    fn wrapper_key(&mut self, param: Span) -> Span {
        match self.wrapped_params().knows(param) {
            true => param,
            false => ANY_FUNCTION,
        }
    }

    /// May the call of a function with the parameter whose name is at `param` give back a wrapper, as
    /// far as this check knows?
    pub(super) fn wraps_so_far(&mut self, param: Span) -> bool {
        let key = self.wrapper_key(param);
        self.wrapped_params().may(param) || self.fn_sites.found.wrappers.contains(&key)
    }

    /// The same, where the call's type depends on it: found out later, the program is checked again.
    pub(super) fn may_wrap(&mut self, param: Span) -> bool {
        let may = self.wraps_so_far(param);
        if !may {
            let key = self.wrapper_key(param);
            self.fn_sites.wraps.asked.insert(key);
        }
        may
    }

    /// The parameters `to` may be given back as wrappers, if a call of the function with
    /// parameter `from` gives one back (`None`: they may), as the body of `by` has it.
    fn note_wrapper(&mut self, by: DefId, from: Option<Span>, to: Vec<Span>) {
        let source = self.wrapped_params();
        if from.is_some_and(|p| source.of_std(p)) {
            return;
        }
        let from = from.map(|p| (p, self.wrapper_key(p)));
        let known = from.is_none_or(|(param, key)| {
            source.may(param) || self.fn_sites.found.wrappers.contains(&key)
        });
        let key = from.map(|f| f.1);
        let own = self.fn_sites.wraps.by.entry(by).or_default();
        for &p in &to {
            if !own.contains(&(p, key)) {
                own.push((p, key));
            }
        }
        if let (false, Some(key)) = (known, key) {
            let passes = self.fn_sites.wraps.passes.entry(key).or_default();
            let new: Vec<Span> = to.into_iter().filter(|p| !passes.contains(p)).collect();
            passes.extend(new);
            return;
        }
        let (mut left, mut late) = (to, false);
        while let Some(p) = left.pop() {
            let sites = &mut self.fn_sites;
            if source.may(p) || !sites.found.wrappers.insert(p) {
                continue;
            }
            late |= sites.wraps.asked.contains(&p);
            left.extend(sites.wraps.passes.get(&p).into_iter().flatten());
            if p != ANY_FUNCTION {
                left.push(ANY_FUNCTION);
            }
        }
        // Where the calls through `any` throw nothing so far, a program found to have one that
        // throws is checked again anyway (`any_calls_now`).
        if late && !self.fn_sites.is_last() && self.any_calls_now() {
            crate::units::at::grew(line!(), file!(), "");
            self.fn_sites.grew = true;
        }
    }

    /// A value of type `found` doesn't fit where it goes.
    pub(crate) fn note_wrapper_refused(&mut self, found: TyId) {
        if self.fn_sites.wraps.widened.is_empty() {
            return;
        }
        let mut parts = vec![found];
        let mut seen = 0;
        while seen < parts.len().min(MOST_PARTS) {
            for t in types::children(self.ty.kind(parts[seen])) {
                if !parts.contains(&t) {
                    parts.push(t);
                }
            }
            seen += 1;
        }
        let wraps = &mut self.fn_sites.wraps;
        let of = wraps.widened.iter().filter(|(_, t)| parts.contains(t));
        wraps.refused.extend(of.map(|w| w.0));
    }

    /// The seeds to check the program with again when this check has errors and some calls took the
    /// errors of a wrapper: without those of the calls a value of which didn't fit where it goes, or
    /// that an error is reported at; if there is none, without any (module docs).
    pub(in crate::throws) fn without_wrappers(&self) -> Option<super::super::FnTypeSeeds> {
        let sites = &self.fn_sites;
        let wraps = &sites.wraps;
        if wraps.widened.is_empty() {
            return None;
        }
        let errors = self.diags.iter().filter(|d| d.is_error());
        // One at a function sema made, at no place in the source, is no wrapper's.
        let at: Vec<Span> = (errors.filter_map(|d| d.labels.first()))
            .map(|l| l.span)
            .filter(|s| *s != Span::DUMMY)
            .collect();
        let holds = |a: &Span, b: &Span| a.file == b.file && a.lo <= b.lo && b.hi <= a.hi;
        let calls = wraps.widened.iter().map(|w| w.0);
        let mut refused = wraps.refused.clone();
        refused.extend((calls.clone()).filter(|c| at.iter().any(|s| holds(s, c) || holds(c, s))));
        if refused.is_empty() {
            if at.is_empty() {
                return None;
            }
            refused.extend(calls);
        }
        let mut off = sites.seeds.wrappers_off.clone();
        off.extend(refused);
        crate::timings::mark("mark: any_calls started over without some wrappers");
        Some(super::super::FnTypeSeeds::with_wrappers_off(
            &sites.seeds,
            off,
        ))
    }

    /// What the body of `def` tells of the wrappers given back, to compare it before and after an
    /// edit.
    pub(crate) fn wrappers_by(&self, def: DefId) -> Vec<(Span, Option<Span>)> {
        let mut own = self
            .fn_sites
            .wraps
            .by
            .get(&def)
            .cloned()
            .unwrap_or_default();
        own.sort_unstable_by_key(|&(p, from)| (p.file, p.lo, from.map(|f| (f.file, f.lo))));
        own
    }
}

impl FnCx<'_, '_> {
    /// The body checked converts `h`, an `any`, to type `t`. Not a wrapper: a value that was no
    /// function before it was made an `any` here, as a `T` itself or the `null` of `x!`.
    pub(crate) fn note_any_as_param(&mut self, h: &hir::Expr, t: TyId) {
        let holds = match &h.kind {
            hir::ExprKind::ToDyn { expr, .. } => self.cx.holds_fn(expr.ty),
            hir::ExprKind::Lit(_) => false,
            _ => true,
        };
        if holds {
            self.note_given_back(None, t);
        }
    }

    /// The body checked gives type `t` to a type parameter in the type of the parameter whose
    /// name is at `param`.
    pub(crate) fn note_wrapper_passed(&mut self, param: Span, t: TyId) {
        self.note_given_back(Some(param), t);
    }

    fn note_given_back(&mut self, from: Option<Span>, t: TyId) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        let mut named = vec![];
        types::collect_params(&self.cx.ty, t, &mut named);
        let Some(by) = self.body_def.or(self.owner).filter(|_| !named.is_empty()) else {
            return;
        };
        // A class's own type parameters are what its constructor is given.
        let ctor = (self.owner).and_then(|o| self.cx.adt(o)?.own_ctor);
        let mut to = vec![];
        for d in self.body_def.into_iter().chain(ctor) {
            for p in &self.cx.fn_info(d).params {
                let mut has = vec![];
                types::collect_params(&self.cx.ty, p.ty, &mut has);
                if has.iter().any(|k| named.contains(k)) && !to.contains(&p.span) {
                    to.push(p.span);
                }
            }
        }
        if !to.is_empty() {
            self.cx.note_wrapper(by, from, to);
        }
    }
}
