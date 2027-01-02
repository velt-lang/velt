//! Functions that put one object into two of their arguments (`add(log, id) { const j = new Job(id);
//! this.jobs.push(j); log.push(j); }`). Called in a lock's callback with the locked value and something outside, such a
//! one shares the object without the lock, and no copy of an argument helps: the function puts what it gets into both.
//! So the call is an error where that is sure, and a warning where it may be.
//!
//! Sure is what is put into both by one name, by stores that run together; stores of which only one runs
//! (`if (ok) { this.jobs.push(j); } else { rejected.push(j); }`) are no such pair.

use std::borrow::Borrow;

use velt_common::{Diagnostic, Span};

use super::dispatch::dispatched;
use super::facts::Facts;
use super::regions::BothSides;
use super::summary::{bits_of, Summaries, Walk};
use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S};
use crate::visit_ref::{self, Visit};

/// One object goes into two arguments: which argument the object is (`None`: the call makes it), the two, the
/// lower first, and whether that is sure.
pub(super) type Both = (Option<usize>, usize, usize, bool);

/// A store in a body: of what local `what` is or holds (`itself`: of just that), into what reaches `into`.
pub(super) struct Put {
    pub what: LocalId,
    pub itself: bool,
    pub into: u64,
    pub at: Span,
}

/// The pairs of arguments of `a` and `b`, which reach those of the function around; whether each is one alone.
pub(super) fn pairs(a: u64, b: u64) -> Vec<(usize, usize, bool)> {
    let one = a.count_ones() == 1 && b.count_ones() == 1;
    let all = bits_of(a).flat_map(|i| bits_of(b).map(move |j| (i, j)));
    let apart = all.filter(|(i, j)| i != j);
    apart.map(|(i, j)| (i.min(j), i.max(j), one)).collect()
}

/// What the stores `puts` of a body put into two arguments: `of` tells which argument a local is, and `None` of one
/// that is a part of one.
pub(super) fn of_puts(
    puts: &[Put],
    ways: &Ways,
    of: impl Fn(LocalId) -> Option<Option<usize>>,
) -> Vec<Both> {
    let mut out = vec![];
    for (n, x) in puts.iter().enumerate() {
        let Some(what) = of(x.what) else { continue };
        let others = puts[n + 1..].iter().filter(|y| y.what == x.what);
        for y in others.filter(|y| y.at != x.at && !ways.exclude(x.at, y.at)) {
            let sure = x.itself
                && y.itself
                && ways.together(x.at, y.at)
                && !ways.assigned.contains(&x.what);
            let pairs = pairs(x.into, y.into).into_iter();
            out.extend(pairs.map(|(i, j, one)| (what, i, j, sure && one)));
        }
    }
    out
}

impl Summaries {
    /// The pairs of arguments of the call at `span` of `callee` that one object goes into (`super::both`), by what
    /// the functions it may run say; of a dispatched call none is sure.
    pub(super) fn both(&self, callee: &Callee, span: Span) -> Vec<Both> {
        match callee {
            Callee::Def(g, _) => {
                (self.get(*g)).map_or(vec![], |s| s.both.iter().copied().collect())
            }
            _ if dispatched(callee) => {
                let mut out = vec![];
                for &t in self.dispatch.targets(span) {
                    let arg = |p| self.dispatch.arg_of(t, p);
                    for &(of, i, j, _) in self.get(t.0).iter().flat_map(|s| &s.both) {
                        if let (Some(i), Some(j)) = (arg(i), arg(j)) {
                            out.push((of.and_then(arg), i, j, false));
                        }
                    }
                }
                out
            }
            _ => vec![],
        }
    }
}

impl<F: Facts + ?Sized> Walk<'_, '_, F> {
    /// What the locals `held` are or hold is stored into what reaches `dest`; `itself`: the one local there is.
    pub(super) fn give(&mut self, held: &[LocalId], dest: u64, itself: bool) {
        if dest == 0 {
            return;
        }
        for &h in held {
            for l in self.links.reached(h) {
                let was = self.given.entry(l).or_insert(0);
                self.changed |= *was | dest != *was;
                *was |= dest;
                let into = Put {
                    what: l,
                    itself: l == h && itself,
                    into: dest,
                    at: self.at,
                };
                self.puts.push(into);
            }
        }
    }

    /// The call at `span` of `callee` puts one object into two of its arguments, which reach `bits`.
    pub(super) fn puts_both<A: Borrow<Expr>>(
        &mut self,
        (callee, span): (&Callee, Span),
        args: &[A],
        bits: &[u64],
    ) {
        for (of, i, j, sure) in self.s.both(callee, span) {
            let (Some(&a), Some(&b)) = (bits.get(i), bits.get(j)) else {
                continue;
            };
            let mut what = None;
            if let Some(E::Local(l, _)) = of
                .and_then(|n| args.get(n))
                .map(|a| &stored(a.borrow()).kind)
            {
                match self.param(*l) {
                    Some(of) => what = of,
                    // (A part of an argument: the flows tell.)
                    None => continue,
                }
            }
            let pairs = pairs(a, b).into_iter();
            self.both
                .extend(pairs.map(|(i, j, one)| (what, i, j, sure && one)));
        }
    }

    /// Is `e` what a call made and stored into one of its arguments, or a local declared as that: which parameters that
    /// one reaches?
    pub(super) fn made_by(&mut self, e: &Expr) -> Option<u64> {
        if self.std {
            return None;
        }
        let (g, args) = match &stored(e).kind {
            E::Local(l, _) => return self.made.get(l).copied(),
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } => (*g, args),
            _ => return None,
        };
        let s = self.s.sums.get(&g)?;
        let (gives, all) = (s.gives, s.returned());
        if gives == 0 || gives != all {
            return None;
        }
        let into = bits_of(gives).filter_map(|i| args.get(i));
        Some(into.fold(0, |b, a| b | self.mentions(a)))
    }

    /// The call at hand puts `value` into what reaches `dest`: where a call in `value` made it and stored it elsewhere,
    /// it is in both.
    pub(super) fn made_goes(&mut self, value: &Expr, dest: u64) {
        if matches!(stored(value).kind, E::Local(..)) {
            return;
        }
        if let Some(into) = self.made_by(value) {
            let pairs = pairs(into, dest).into_iter();
            self.both.extend(pairs.map(|(i, j, one)| (None, i, j, one)));
        }
    }

    /// Which parameter local `l` is, `Some(None)` for none; `None`: it may be a part of one.
    pub(super) fn param(&self, l: LocalId) -> Option<Option<usize>> {
        match self.params.iter().position(|p| *p == l) {
            Some(i) => Some(Some(i)),
            None if self.made.contains_key(&l) => Some(None),
            None => self.alias.get(&l).is_none_or(|&a| a == 0).then_some(None),
        }
    }
}

/// A call that puts one object into the locked value and outside it (module docs).
pub(super) fn both_error(cx: &mut Ctx, (at, name, outside, sure): BothSides) {
    let name = name.map_or_else(|| "this call".to_string(), |n| format!("`{n}`"));
    let does = match sure {
        true => "puts",
        false => "may put",
    };
    let msg = format!("{name} {does} one object into the locked value and into what is outside it, where it is used without the lock");
    let d = match sure {
        true => Diagnostic::error(msg, at),
        false => Diagnostic::warning(msg, at),
    };
    cx.error(d.with_label(outside, "this is outside the lock").with_note(
        "let the function return the object, and store that here (`out.push(v.add(1))`): what goes out is a copy then; or give out a copy in the function (`x.clone()`)",
    ));
}

/// What is stored where `e` is: `e` without the shares and the conversions around it.
pub(super) fn stored(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => stored(&args[0]),
        E::Upcast(x) | E::WrapSome(x) | E::UnwrapSome(x, _) | E::Downcast(x) => stored(x),
        _ => e,
    }
}

/// How the parts of a body exclude each other.
#[derive(Default)]
pub(super) struct Ways {
    /// The branches, each with the whole it is one of.
    branches: Vec<(Span, Span)>,
    pub(super) loops: Vec<Span>,
    /// Where the body, or a turn of a loop, ends.
    exits: Vec<Span>,
    /// The locals given another value.
    assigned: Vec<LocalId>,
}

fn panics(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Panic),
            ..
        }
    )
}

fn within(s: Span, o: Span) -> bool {
    o.lo <= s.lo && s.hi <= o.hi
}

impl Ways {
    pub(super) fn of(b: &Block) -> Ways {
        let mut w = Ways::default();
        visit_ref::block(b, &mut w);
        w
    }

    /// Does only one of `a` and `b` run: in two branches of one, or the later one not after the first?
    pub(super) fn exclude(&self, a: Span, b: Span) -> bool {
        let (a, b) = if a.lo <= b.lo { (a, b) } else { (b, a) };
        self.branches.iter().any(|&(x, whole)| {
            let other = |y: &(Span, Span)| y.1 == whole && y.0 != x && within(b, y.0);
            let ends =
                || (self.exits.iter()).any(|e| within(*e, x) && e.lo >= a.hi && self.level(*e, x));
            within(a, x) && !within(b, x) && (self.branches.iter().any(other) || ends())
        })
    }

    /// Is `e` in branch `x` itself, not in one of its branches?
    fn level(&self, e: Span, x: Span) -> bool {
        !(self.branches.iter()).any(|(y, _)| *y != x && within(*y, x) && within(e, *y))
    }

    /// Does `a` run whenever `b` does (but for the loops `but`), before or after it?
    pub(super) fn leads(&self, a: Span, b: Span, but: &[Span]) -> bool {
        let (all, turns) = (self.branches.iter().map(|x| &x.0), self.loops.iter());
        let round = all.chain(turns.filter(|l| !but.contains(l)));
        let mut round = round.filter(|s| within(a, **s));
        let out = |e: &Span| a.lo >= b.hi && e.lo >= b.hi && e.hi <= a.lo;
        round.all(|s| within(b, *s)) && !self.exits.iter().any(out)
    }

    /// Does `a` run whenever the body does?
    pub(super) fn always(&self, a: Span) -> bool {
        let round = self.branches.iter().map(|x| &x.0).chain(&self.loops);
        let out = |e: &Span| e.hi <= a.lo;
        !round.into_iter().any(|s| within(a, *s)) && !self.exits.iter().any(out)
    }

    /// Do `a` and `b` run together: in the same branches and loops, with no way out between them?
    fn together(&self, a: Span, b: Span) -> bool {
        let (a, b) = if a.lo <= b.lo { (a, b) } else { (b, a) };
        let same = |s: &Span| within(a, *s) == within(b, *s);
        let out = |e: &Span| e.lo >= a.hi && e.hi <= b.lo;
        self.branches.iter().all(|(s, _)| same(s))
            && self.loops.iter().all(same)
            && !self.exits.iter().any(out)
    }
}

impl Visit for Ways {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::While { .. } | S::ForOf { .. } => self.loops.push(s.span),
            S::If { then, els, .. } => {
                self.branches.push((then.span, s.span));
                self.branches.extend(els.iter().map(|b| (b.span, s.span)));
            }
            S::Try { body, catch, .. } => {
                self.branches.push((body.span, body.span));
                self.branches
                    .extend(catch.iter().map(|(_, b)| (b.span, b.span)));
            }
            S::Return(_) | S::Break(_) | S::Continue(_) => self.exits.push(s.span),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::If { then, els, .. } => {
                self.branches.push((then.span, e.span));
                self.branches.push((els.span, e.span));
            }
            // (`x!`: the one arm runs, or nothing after it does.)
            E::Match { arms, .. } if arms.iter().filter(|a| !panics(&a.body)).count() < 2 => {}
            E::Match { arms, .. } => {
                let arms = arms.iter().map(|a| (a.body.span, e.span));
                self.branches.extend(arms);
            }
            E::Logical { rhs, .. } => self.branches.push((rhs.span, rhs.span)),
            E::Throw(_) => self.exits.push(e.span),
            E::Assign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.assigned.push(l);
                }
            }
            _ => {}
        }
    }
}
