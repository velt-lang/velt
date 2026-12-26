//! Which functions a check turns the errors of calls through `any` off in (#5681,
//! [`Ctx::without_any_calls`]). In a program whose calls through `any` throw (`any_calls`), a place
//! that takes an error by its type may not take an `any`: a `catch` body written for the errors the
//! `try` throws itself, a generator held as an `Iterator<T>`, a function given to a function type
//! whose `throws` names other errors. The errors of calls through `any` are never a compile error,
//! so a check that reports errors, or an `any` lowering can't send on, is followed by (after one
//! without what sites took by their type alone, `FnTypeSeeds::any_loose_off`, when some did):
//!
//! 1. One in which no call through `any` throws, as in a program that converts no throwing
//!    function. Its errors are the program's.
//! 2. When it has none, one in which the calls throw nothing in some functions only: those the
//!    first check refused as values or at their `throws` (`FnSites::proxy_refused`), those named
//!    where it reported an error (the body of the `try` for one in its `catch`, else the
//!    statement), and what their bodies name, transitively. What such a call throws is reported as
//!    uncaught, unless a `try` in the function itself has a `catch` for it; the calls of the rest
//!    of the program reach theirs. A function that throws nothing in the check of step 1 and is
//!    only called by name (`FnTypeSeeds::any_calls_only`) keeps its errors for its other callers:
//!    a call of it in one of those functions throws nothing instead. The next checks add functions
//!    while errors are left, also (when they add none) every function used as a value.
//! 3. After [`MOST_TRIED`] of those, the check of step 1 again.
//!
//! Names are matched by text, as for a typed proxy's field reads (`proxy_field_fns`).

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use super::proxy_field_fns::{FnNode, Index, Names};
use super::FnTypeSeeds;
use crate::body::FnCx;
use crate::ctx::Ctx;

/// How many checks look for the functions, at most (module docs).
const MOST_TRIED: u32 = 3;

/// The `catch` bodies and the statements around the errors at `at`.
struct Around<'a> {
    at: Vec<Span>,
    /// Per error, the body of the `try` whose `catch` body is the smallest around it.
    tries: Vec<Option<&'a ast::Block>>,
    /// Per error, the smallest statement around it.
    stmts: Vec<Option<&'a ast::Stmt>>,
}

fn inside(s: Span, of: Span) -> bool {
    s.file == of.file && of.lo <= s.lo && s.hi <= of.hi
}

impl<'a> Visit<'a> for Around<'a> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        for (i, &at) in self.at.iter().enumerate() {
            // Statements are visited from the outside in.
            if inside(at, s.span) {
                self.stmts[i] = Some(s);
            }
            if let ast::StmtKind::Try {
                body,
                catch: Some((_, c)),
                ..
            } = &s.kind
            {
                if inside(at, c.span) {
                    self.tries[i] = Some(body);
                }
            }
        }
    }
}

impl Ctx<'_> {
    /// The seeds to check the program with again (module docs): when this check, of a program
    /// whose calls through `any` throw, has errors, or dropped a report whose `any` can't leave as
    /// what it holds ([`Ctx::any_call_report`]); or when it is the one after that and has none. What
    /// the checks so far found may rest on the `any` (the sets of function types it was stored
    /// into), so the next check starts over.
    pub(crate) fn without_any_calls(&self) -> Option<FnTypeSeeds> {
        let sites = &self.fn_sites;
        let seeds = &sites.seeds;
        let errors = crate::error_count(self) > 0;
        // With one error type no type says what such a call throws, so no error comes from it but
        // that of a `throws never`, which is the program's.
        if super::common::common().types {
            return None;
        }
        if seeds.any_calls_off {
            let (at, refused) = seeds.any_calls_from.as_ref().filter(|_| !errors)?;
            let only = self.only_any_calls();
            let off_in = self.any_calls_off_fns(at, refused, &only)?;
            crate::timings::mark(
                "mark: any_calls started over with the flag but in some functions",
            );
            return Some(FnTypeSeeds::any_calls_off_in(seeds, off_in, only));
        }
        if !self.any_calls_flagged() || !(sites.found.any_calls_off || errors) {
            return None;
        }
        // First only without the wrappers' errors that don't fit (`wrappers::found`).
        if let Some(s) = self.without_wrappers() {
            return Some(s);
        }
        // Then without what sites took by their type alone (`promise_sites`).
        if sites.found.any_loose {
            crate::timings::mark("mark: any_calls started over without loose sites");
            return Some(FnTypeSeeds::without_any_loose(seeds));
        }
        let at: Vec<Span> = (self.diags.iter())
            .filter(|d| d.is_error() && !self.is_settled(d))
            .filter_map(|d| d.labels.first())
            .map(|l| l.span)
            .collect();
        let refused = &sites.proxy_refused;
        if (1..MOST_TRIED).contains(&seeds.any_calls_tried) {
            let only = &seeds.any_calls_only;
            if let Some(off_in) = self.any_calls_off_fns(&at, refused, only) {
                crate::timings::mark("mark: any_calls started over, off in more functions");
                return Some(FnTypeSeeds::any_calls_off_in(seeds, off_in, only.clone()));
            }
        }
        crate::timings::mark("mark: any_calls started over without the flag");
        let from = (seeds.any_calls_tried == 0).then(|| (at, refused.clone()));
        Some(FnTypeSeeds::without_any_calls(seeds, from))
    }

    /// Do calls through `any` throw in this check, which none is turned off in?
    pub(crate) fn any_calls_tell(&self) -> bool {
        let seeds = &self.fn_sites.seeds;
        self.any_calls_flagged() && !seeds.any_calls_off && seeds.any_calls_tried == 0
    }

    /// Is a check with the errors reported so far started over without some errors of proxies or of
    /// calls through `any` ([`Self::without_proxy_fields`], [`Self::without_any_calls`]), whatever
    /// a further round adds to them?
    pub(crate) fn starts_over_with_errors(&self) -> bool {
        let s = &self.fn_sites;
        let any_calls = self.any_calls_flagged() && !s.seeds.any_calls_off;
        !super::common::common().types
            && crate::error_count(self) > 0
            && (s.counts_proxy_fields() || any_calls)
    }

    /// The functions that throw nothing in this check, in which no call through `any` does, and
    /// whose calls say so by their definition (`ThrowSrc::Call`): no closures, async functions or
    /// generators, whose errors go by their types, nor methods of the program, which an override or
    /// an interface may stand for. Those of the standard library too: a call through `any` counts
    /// what the `Proxy` method it may run throws (`FnCx::any_op`), and that calls the target.
    fn only_any_calls(&self) -> FxHashSet<Span> {
        use crate::defs::{DefInfo, FnKind};
        let throws_none = |i: usize| {
            let DefInfo::Fn(f) = &self.info[i] else {
                return false;
            };
            let by_def = match f.kind {
                FnKind::Free => true,
                FnKind::Method | FnKind::Static => self.scopes[f.module].is_std,
                _ => false,
            };
            by_def
                && !f.is_async
                && !f.is_generator
                && (self.fn_throws(crate::hir::DefId(i as u32))).is_none_or(|t| t == self.ty.never)
        };
        (0..self.info.len())
            .filter(|&i| throws_none(i))
            .map(|i| self.def_spans[i])
            .filter(|&s| s != Span::DUMMY)
            .collect()
    }

    /// The functions and `try` bodies to turn the calls through `any` off in (module docs, 2)
    /// after a check that reported errors `at` and refused the functions `refused`, with those
    /// that are; `None` when it finds no other. `only`: `FnTypeSeeds::any_calls_only`.
    fn any_calls_off_fns(
        &self,
        at: &[Span],
        refused: &FxHashSet<Span>,
        only: &FxHashSet<Span>,
    ) -> Option<FxHashSet<Span>> {
        let off = &self.fn_sites.seeds.any_calls_off_in;
        let mut around = Around {
            tries: vec![None; at.len()],
            stmts: vec![None; at.len()],
            at: at.to_vec(),
        };
        for m in self.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut around);
        }
        let mut names: FxHashSet<&str> = FxHashSet::default();
        let mut out: FxHashSet<Span> = off.iter().chain(refused).copied().collect();
        for (t, s) in around.tries.iter().zip(&around.stmts) {
            if let Some(body) = t {
                out.insert(body.span);
                names.extend(Names::of(|n| visit::walk_block(body, n)));
            } else if let Some(s) = s {
                names.extend(Names::of(|n| visit::walk_stmt(s, n)));
            }
        }
        let ix = Index::of(self);
        let passed = |f: &FnNode| {
            let only = f.spans.iter().any(|s| only.contains(s));
            only && !f.name.is_some_and(|n| ix.is_value(n))
        };
        let seed = |f: &FnNode| {
            f.spans
                .iter()
                .any(|s| refused.contains(s) || off.contains(s))
                || f.name.is_some_and(|n| names.contains(n) && !passed(f))
        };
        let mut more = out.clone();
        more.extend(ix.grow_through(&seed, &|f| !passed(f)));
        if more.iter().any(|s| !off.contains(s)) {
            return Some(more);
        }
        out.extend(ix.grow(&|f| seed(f) || f.name.is_none_or(|n| ix.is_value(n))));
        out.iter().any(|s| !off.contains(s)).then_some(out)
    }
}

impl FnCx<'_, '_> {
    /// Do the calls through `any` being checked throw nothing: in a `try` whose body
    /// [`Ctx::without_any_calls`] turned off, or, outside one with a `catch`, in such a function?
    pub(crate) fn any_calls_off_here(&self) -> bool {
        let off_in = &self.cx.fn_sites.seeds.any_calls_off_in;
        if off_in.is_empty() {
            return false;
        }
        match self.f.catch_depth > 0 {
            true => self.f.any_try_off,
            false => self.checked_in(off_in),
        }
    }

    /// Is `s` a call that throws only what calls through `any` do, where those throw nothing
    /// (`FnTypeSeeds::any_calls_only`)?
    pub(crate) fn any_calls_only_in(&self, s: &crate::defs::ThrowSrc) -> bool {
        let only = &self.cx.fn_sites.seeds.any_calls_only;
        let crate::defs::ThrowSrc::Call(d, ..) = s else {
            return false;
        };
        !only.is_empty()
            && only.contains(&self.cx.def_spans[d.0 as usize])
            && self.any_calls_off_here()
    }
}
