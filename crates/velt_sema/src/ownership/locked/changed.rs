//! A captured object that a `with` callback changes, and may store into the locked value (`super::moves`).
//!
//! - Changed and not stored, or stored only after the last change: its capture stays a reference.
//!   Taken along into the lock it would be copied where something else holds it, and the change be
//!   made to that copy, also where the callback changes it under another name (`const u = it; u.n = 9`).
//! - Changed after the store (`v.items.push(it); it.n = 9`): what is stored of a reference is a copy made
//!   at the store, which the change doesn't reach, so it is taken along, as an `RwLock`'s `write`
//!   does too. Where it can't be, or the code before it gave the object to something else, one of
//!   the two would miss the change: a warning says so.

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use super::regions::Regions;
use super::stores;
use super::summary::Summaries;
use super::values::Resolver;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, Stmt,
    StmtKind as S,
};
use crate::visit_ref::{self, Visit};

/// What a callback does with a capture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Does {
    /// Changes nothing that it reaches.
    Reads,
    /// Changes it, and stores nothing of it afterwards changed.
    Changes,
    /// May change it after it stored (a part of) it into the value: where, if it is known that it does.
    ChangesStored(Option<After>),
}

/// A store into the value, and a change after it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct After {
    stored: Span,
    changed: Span,
}

/// A variable of the function making the callback that is changed after its store, where one of
/// the two objects misses the change.
pub(super) type Missed = (LocalId, After);

/// What callback `c`, whose body is `cb`, does with its capture `inner`.
pub(super) fn does(
    cx: &mut Ctx,
    s: &Summaries,
    res: &mut Resolver,
    (c, cb): (DefId, &FnDef),
    inner: LocalId,
) -> Does {
    let changed = res.changes.of(cx, cb, inner);
    if changed.is_empty() {
        return Does::Reads;
    }
    let stored = entries(cx, s, res, (c, cb), inner);
    if stored.iter().any(|&(d, _)| d != c) {
        return Does::ChangesStored(None);
    }
    let Some(first) = stored.iter().map(|(_, at)| *at).min_by_key(|at| at.lo) else {
        return Does::Changes;
    };
    let mut ways = Ways::default();
    visit_ref::block(&cb.body.block, &mut ways);
    // (One that a called function may make to what it only reads, as far as its capture tells, isn't sure.)
    let writes = (cb.captures.iter()).any(|k| k.inner == inner && k.mode == PassMode::BorrowMut);
    let after = (changed.iter())
        .filter(|(at, here)| (writes || *here) && at.lo >= first.hi && ways.leads(first, *at))
        .min_by_key(|(at, _)| at.lo);
    if let Some(&(changed, _)) = after {
        let stored = first;
        return Does::ChangesStored(Some(After { stored, changed }));
    }
    // (A loop around the first store may come back to a change.)
    match changed.iter().any(|(at, _)| at.hi > first.lo)
        || ways.loops.iter().any(|l| within(first, *l))
    {
        true => Does::ChangesStored(None),
        false => Does::Changes,
    }
}

/// Where something that capture `inner` of callback `c` reaches goes into the value, were it a reference:
/// what may do so counts, as the stores of the lock's callbacks take it (`super::stores`).
fn entries(
    cx: &mut Ctx,
    s: &Summaries,
    res: &mut Resolver,
    (c, cb): (DefId, &FnDef),
    inner: LocalId,
) -> FxHashSet<(DefId, Span)> {
    let (bodies, resolved, (named, closures)) = super::take_bodies(cx, res, c);
    let mut copy = bodies.clone();
    crate::body::lazy_std::put_bodies_back(cx, bodies);
    let mut r = Regions::new(c, &mut copy, &FxHashSet::default());
    // The others are as the callback's own variables: what of this one goes into them may go on into
    // the value, what they hold by themselves isn't asked about.
    for k in cb.captures.iter().filter(|k| k.inner != inner) {
        r.forget(c, k.inner);
    }
    r.sums = s.sums.clone();
    r.resolved = resolved;
    (r.named, r.closures) = (named, closures);
    r.note_results(&mut copy);
    r.find_own_new(cx, &copy);
    r.find_only_called(&copy);
    stores::grow(cx, &mut r, s, &mut copy);
    r.entered
}

fn within(s: Span, o: Span) -> bool {
    o.lo <= s.lo && s.hi <= o.hi
}

/// The loops and branches of a body.
#[derive(Default)]
struct Ways {
    loops: Vec<Span>,
    /// A branch, the `if` it is of, and whether it ends the block around that.
    branches: Vec<(Span, Span, bool)>,
}

impl Ways {
    /// May code at `to`, further down than `from`, run after it?
    fn leads(&self, from: Span, to: Span) -> bool {
        !(self.branches.iter()).any(|&(branch, whole, ends)| {
            within(from, branch) && !within(to, branch) && (ends || within(to, whole))
        })
    }

    fn branch(&mut self, b: &Block, whole: Span) {
        let ends = b
            .stmts
            .last()
            .is_some_and(|s| matches!(s.kind, S::Return(_) | S::Break(_) | S::Continue(_)));
        self.branches.push((b.span, whole, ends));
    }
}

impl Visit for Ways {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::While { .. } | S::ForOf { .. } => self.loops.push(s.span),
            S::If { then, els, .. } => {
                self.branch(then, s.span);
                if let Some(b) = els {
                    self.branch(b, s.span);
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::If { then, els, .. } = &e.kind {
            self.branches.push((then.span, e.span, false));
            self.branches.push((els.span, e.span, false));
        }
    }
}

/// Does body `f` give its variable `l` another value?
pub(super) fn assigned(f: &FnDef, l: LocalId) -> bool {
    let mut found = false;
    visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
        if let E::Assign { place, .. } = &e.kind {
            found |= matches!(place.kind, E::Local(x, _) if x == l);
        }
    });
    found
}

/// Warn about the variables `missed` of callback `c`: an object stored into the value and changed
/// afterwards, where the change reaches only the stored one or only the program's own.
pub(super) fn warn(
    cx: &mut Ctx,
    res: &mut Resolver,
    c: DefId,
    missed: Vec<Missed>,
    reported: &mut FxHashSet<Span>,
) {
    let Some(f) = res.parent(cx, c) else { return };
    for (l, After { stored, changed }) in missed {
        let Some(Def::Fn(body)) = &cx.defs[f.0 as usize] else {
            return;
        };
        let name = body.body.locals[l.0 as usize].name.clone();
        if !reported.insert(changed) {
            continue;
        }
        cx.error(
            Diagnostic::warning(
                format!("`{name}` may be changed here after it was stored in the locked value, which got an object of its own: the change reaches only one of the two"),
                changed,
            )
            .with_label(stored, "stored here: the value may not share an object with code outside the lock")
            .with_note(format!("change `{name}` before storing it")),
        );
    }
}

/// Does function `f` give the object of its local `l` to something else than callback `at`: store it,
/// pass it on, or name it again?
pub(super) fn given(cx: &Ctx, f: DefId, l: LocalId, at: Span) -> bool {
    struct Given {
        local: LocalId,
        at: Span,
        found: bool,
    }
    impl Given {
        fn is(&self, e: &Expr) -> bool {
            match &e.kind {
                E::Local(l, _) => *l == self.local,
                E::Upcast(x) | E::WrapSome(x) => self.is(x),
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } => args.iter().any(|a| self.is(a)),
                _ => false,
            }
        }
    }
    impl Visit for Given {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let { init: Some(e), .. } = &s.kind {
                self.found |= self.is(e);
            }
        }
        fn expr(&mut self, e: &Expr) {
            if self.at.lo <= e.span.lo && e.span.hi <= self.at.hi {
                return;
            }
            self.found |= match &e.kind {
                E::Assign { value, .. } => self.is(value),
                E::ArrayLit(xs) | E::Tuple(xs) | E::AdtLit { fields: xs, .. } => {
                    xs.iter().any(|x| self.is(x))
                }
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    ..
                } => false,
                // (Its own methods have it as the first argument.)
                E::Call { args, .. } => args.iter().skip(1).any(|a| self.is(a)),
                _ => false,
            };
        }
    }
    let Some(Def::Fn(body)) = &cx.defs[f.0 as usize] else {
        return true;
    };
    let mut g = Given {
        local: l,
        at,
        found: false,
    };
    visit_ref::block(&body.body.block, &mut g);
    g.found
}
