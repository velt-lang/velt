//! Objects that a function makes, puts into an argument and gives back or puts into another one too
//! (`addTo(id, to) { const n = this.add(id); to.push(n); return n; }`, `add` keeping it in `this.nodes`). By the
//! summaries a part of `this` goes into `to`, and the result is a part of `this`; but it is a new object, and of what
//! was in `this` before nothing goes anywhere. Where that matters, the checks of the callbacks ask here.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::dispatch::dispatched;
use super::facts::TypeFacts;
use super::regions::{IN, MOVED};
use super::summary::{bit, bits_of, outer_mode, Summaries, Summary};
use crate::body::places::is_place;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, PassMode, UseMode};

impl Summaries {
    /// Finds [`Summaries::firm`]: `handing` are the functions whose results may hold an argument only because they
    /// were stored into it. They and those that call them are summarized again without that.
    pub(super) fn find_firm(
        &mut self,
        cx: &mut Ctx,
        learned: &mut TypeFacts,
        handing: FxHashSet<DefId>,
        callees: &FxHashMap<DefId, FxHashSet<DefId>>,
    ) {
        if handing.is_empty() {
            return;
        }
        let whole = self.sums.clone();
        self.in_firm = true;
        let mut todo: Vec<DefId> = handing.into_iter().collect();
        todo.sort_unstable();
        let mut firm: FxHashMap<DefId, Summary> = FxHashMap::default();
        // (Each can only lose flows and results; the bound is for functions that call each other.)
        let mut left = 8 * whole.len();
        while let (Some(d), 1..) = (todo.pop(), left) {
            left -= 1;
            let Some((new, ..)) = self.one(cx, learned, d) else {
                continue;
            };
            if self.sums.get(&d) == Some(&new) {
                continue;
            }
            std::rc::Rc::make_mut(&mut self.sums).insert(d, new.clone());
            firm.insert(d, new);
            let mut callers: Vec<DefId> = (callees.iter())
                .filter(|(c, of)| of.contains(&d) && !todo.contains(c))
                .map(|(c, _)| *c)
                .collect();
            callers.sort_unstable();
            todo.extend(callers);
        }
        self.in_firm = false;
        self.sums = whole;
        // Cut short, nothing is told.
        if left > 0 {
            self.firm = firm;
        }
    }

    /// Does the call at `span` of `callee` put only what it makes, and not what argument `a` held before, from `a`
    /// into argument `b`?
    pub(super) fn only_made(&self, callee: &Callee, span: Span, (a, b): (usize, usize)) -> bool {
        if self.firm.is_empty() {
            return false;
        }
        let kept = |g: DefId, f: (usize, usize)| {
            (self.firm.get(&g)).is_none_or(|firm| firm.flows.contains(&f))
        };
        match callee {
            Callee::Def(g, _) => !kept(*g, (a, b)),
            _ if dispatched(callee) => {
                let targets = self.dispatch.targets(span);
                !targets.is_empty()
                    && targets.iter().all(|&t| {
                        let arg = |p| self.dispatch.arg_of(t, p);
                        let all = self.get(t.0).into_iter().flat_map(|s| &s.flows);
                        let mut of = all.filter(|f| arg(f.0) == Some(a) && arg(f.1) == Some(b));
                        self.get(t.0).is_some() && of.all(|f| !kept(t.0, *f))
                    })
            }
            _ => false,
        }
    }

    /// Is `e` a call that gives an object it made, which it also stored into one of its arguments of the locked value
    /// (`bits`: what each reaches)?
    pub(super) fn gives_made(&self, e: &Expr, mut bits: impl FnMut(&Expr) -> u8) -> bool {
        let E::Call {
            callee: Callee::Def(g, _),
            args,
        } = &e.kind
        else {
            return false;
        };
        let (Some(firm), Some(all)) = (self.firm.get(g), self.get(*g)) else {
            return false;
        };
        let (firm, all) = (firm.returned(), all.returned());
        let mut made = false;
        for i in bits_of(all) {
            let inside = (args.get(i)).is_some_and(|a| bits(a) & (IN | MOVED) != 0);
            if inside && firm & bit(i) != 0 {
                return false;
            }
            made |= inside;
        }
        made
    }

    /// May the call at `span` of `callee` change argument `a` itself, by how it is passed or by what the functions it
    /// may run take it as (what another call gives has no mode: `q.get(1)!.add(2)`)?
    pub(super) fn changes_arg(
        &self,
        cx: &Ctx,
        (callee, span): (&Callee, Span),
        args: &[Expr],
        a: usize,
    ) -> bool {
        if is_place(&args[a]) && outer_mode(&args[a]) == Some(UseMode::BorrowMut) {
            return true;
        }
        // (The library changes its receiver; what else it gets it only stores, as `splice` does.)
        if let Callee::Def(g, _) = callee {
            if a > 0 && cx.scopes[cx.fn_info(*g).module].is_std {
                return false;
            }
        }
        let takes = |g: DefId, p: usize| match (cx.raised_modes_of(g), cx.defs.get(g.0 as usize)) {
            (Some(modes), _) => modes.get(p) == Some(&PassMode::BorrowMut),
            (None, Some(Some(Def::Fn(f)))) => {
                (f.params.get(p)).is_some_and(|p| p.mode == PassMode::BorrowMut)
            }
            _ => false,
        };
        match callee {
            Callee::Def(g, _) => takes(*g, a),
            _ if dispatched(callee) => self.dispatch.targets(span).iter().any(|&t| {
                let mut ps = (0..64).filter(|&p| self.dispatch.arg_of(t, p) == Some(a));
                ps.any(|p| takes(t.0, p))
            }),
            _ => false,
        }
    }

    /// Is `e` a closure written there that stores nothing of what it is given or captured?
    pub(super) fn stores_none(&self, e: &Expr) -> bool {
        let E::Closure(n) = e.kind else {
            return false;
        };
        let known = self.is_wanted(n);
        known && self.get(n).is_some_and(|s| s.flows.is_empty())
    }
}
