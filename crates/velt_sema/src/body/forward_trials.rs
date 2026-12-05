//! The trial checks of variables used before their declaration (`forward_consts`): the types
//! they give, once per declaration, and what makes one unfit to keep.
//!
//! A trial of `b` may run inside the trial of `a` (`b` is first used between `a`'s first use and
//! its declaration, or in `a`'s initializer: `const a = () => b(); const b = () => k;`). There,
//! `a` is a stand-in of the error type, and so is every variable the trial of `a` declares from
//! it. A type of `b` whose initializer reads one of them is right for `a`'s trial only: it is not
//! kept, and `b`'s own trial, where the block first uses it, gives its type (two pairs of
//! mutually recursive closures reading a later `const k`: the trial of `k` checks the second
//! pair, whose closures read the stand-in `k`).
//!
//! A chain of them (`c0` calls `c1`, `c1` calls `c2`, … the last reads `k`) would nest a trial
//! per link; [`FnCx::forward_prewarm`] checks the links from the last one first, each where the
//! block first uses the chain, so each trial finds the next link's type kept.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;
use velt_syntax::ast::{self, StmtKind as S};

use super::forward_consts::{inert, Forward};
use super::FnCx;
use crate::hir::TyId;

/// The trial checks of a function's variables used before their declaration.
#[derive(Default)]
pub(crate) struct Trials {
    /// The kept type of each such variable, by the span of its name.
    pub tys: FxHashMap<Span, TyId>,
    /// The variables whose trials are running, outermost first: their names' spans, which are
    /// the spans of their stand-ins.
    stack: Vec<Span>,
    /// The outermost running trial (index into `stack`) whose stand-in, or a variable declared
    /// from one, the code checked since the last [`Trials::start`] read (`usize::MAX`: none).
    dep: usize,
    /// The variables declared in running trials from a stand-in (`dep` when they were declared),
    /// by the span of their names.
    derived: Vec<(Span, usize)>,
}

impl Trials {
    /// Is a trial running?
    pub fn running(&self) -> bool {
        !self.stack.is_empty()
    }

    /// The check of a statement or an initializer of a running trial starts.
    pub fn start(&mut self) {
        self.dep = usize::MAX;
    }

    /// A read of the local declared at `at`, while a trial runs.
    pub fn read(&mut self, at: Span) {
        let d = match self.stack.iter().position(|&s| s == at) {
            Some(d) => d,
            None => match self.derived.iter().rev().find(|(s, _)| *s == at) {
                Some(&(_, d)) => d,
                None => return,
            },
        };
        self.dep = self.dep.min(d);
    }

    /// The local named at `at` is declared, while a trial runs: one declared after its statement
    /// read a stand-in depends on it.
    pub fn declared(&mut self, at: Span) {
        if self.dep != usize::MAX {
            self.derived.push((at, self.dep));
        }
    }

    /// The trial of the variable named at `name` starts: `(its index, the derived length)`.
    pub fn push(&mut self, name: Span) -> (usize, usize) {
        self.stack.push(name);
        self.dep = usize::MAX;
        (self.stack.len() - 1, self.derived.len())
    }

    /// The trial pushed as `(index, derived)` ends; `read` is whether its initializer read a
    /// stand-in of an enclosing trial, or a variable declared from one (its type is not kept).
    pub fn pop(&mut self, (index, derived): (usize, usize)) -> bool {
        let outer = self.dep < index;
        self.stack.truncate(index);
        self.derived.truncate(derived);
        self.dep = usize::MAX;
        outer
    }
}

impl FnCx<'_, '_> {
    /// Before the trials of the variables `forward` says statement `i` of `stmts` is the first to
    /// use, outside any trial: the types of the chains their trials would check nested (a
    /// variable first used in the declaration of another, `const a = () => b(); const b = () =>
    /// c(); …`), from the last link to the first, each in a trial of its own here. Only a link
    /// whose trial sees nothing of the statements from `i` to its first use: they only declare
    /// values (no code runs), and none of what they and the trials around it declare is read
    /// by its statements or its initializer. Any other link is checked inside the trial around
    /// it, as before.
    pub(super) fn forward_prewarm(&mut self, stmts: &[ast::Stmt], forward: &[Forward], i: usize) {
        if self.forward.running() {
            return;
        }
        // The links, depth first: the variables first used at another's declaration.
        let at = |d: usize| {
            let lo = forward.partition_point(|f| f.first < d);
            (lo..forward.len()).take_while(move |&k| forward[k].first == d)
        };
        let mut order: Vec<usize> = vec![];
        let mut seen: FxHashSet<usize> = FxHashSet::default();
        let mut work: Vec<(usize, bool)> = at(i)
            .flat_map(|k| at(forward[k].decl).map(|m| (m, false)))
            .collect();
        while let Some((k, done)) = work.pop() {
            if done {
                order.push(k);
                continue;
            }
            if !seen.insert(k) || self.forward.tys.contains_key(&forward[k].at) {
                continue;
            }
            work.push((k, true));
            work.extend(at(forward[k].decl).map(|m| (m, false)));
        }
        if order.is_empty() {
            return;
        }
        // What the statements from `i` up to each first use declare, and who reads it.
        for k in order {
            let f = &forward[k];
            let S::Var(v) = &stmts[f.decl].kind else {
                continue;
            };
            let (ast::PatternKind::Ident(name), Some(init), None) =
                (&v.pattern.kind, &v.init, &v.ty)
            else {
                continue;
            };
            if self.forward.tys.contains_key(&name.span) || !self.forward_alone(stmts, forward, i, f)
            {
                continue;
            }
            self.forward_trial_ty((stmts, forward), (f.first, f.decl), name, init);
        }
    }

    /// Does the trial of `f` see nothing of the statements of `stmts` from `i` to its first use
    /// ([`Self::forward_prewarm`])?
    fn forward_alone(&self, stmts: &[ast::Stmt], forward: &[Forward], i: usize, f: &Forward) -> bool {
        use crate::nested_closures::scan::scan_stmt;
        let mut hidden: FxHashSet<&str> = FxHashSet::default();
        for s in &stmts[i..f.first] {
            let S::Var(v) = &s.kind else { return false };
            let (ast::PatternKind::Ident(n), Some(e)) = (&v.pattern.kind, &v.init) else {
                return false;
            };
            if !inert(e) {
                return false;
            }
            hidden.insert(n.name.as_str());
        }
        for g in forward.iter().take_while(|g| g.first < f.first) {
            if g.first >= i {
                hidden.insert(g.name.as_str());
            }
        }
        (f.first..=f.decl).all(|j| scan_stmt(&stmts[j]).refs.iter().all(|r| !hidden.contains(r.as_str())))
    }
}
