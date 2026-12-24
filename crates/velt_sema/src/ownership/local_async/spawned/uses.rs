//! Where a body uses its locals, for the check of spawned calls ([`super`]): whether the program
//! reads a value after the call that gave it to a task. Made once per body, whatever the number of
//! calls in it.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::changes::{Memo, Root, Roots};
use super::super::reach::{is_part, plain, reached_locals, reaches};
use super::body::{declared, Used};
use super::unshared;

/// Of so many values changed in one body it is asked whether they are read out of what holds them:
/// each asks for a walk of the body.
const MAX_THROUGH: usize = 64;

/// How often a body's locals are looked at for what they are made of, at most.
const MAX_ROUNDS: usize = 32;

pub(super) struct Uses {
    /// The first call at each span: the numbers of its first and last expression.
    calls: FxHashMap<Span, (usize, usize)>,
    /// The expressions that read each local, or make a closure that captures it.
    reads: FxHashMap<LocalId, Vec<usize>>,
    /// The bodies of the loops.
    loops: Vec<Loop>,
    /// The places read and the calls made ([`Uses::through`]).
    places: Vec<(usize, Expr)>,
    /// The locals whose object the body freezes.
    frozen: FxHashSet<LocalId>,
    /// What each local is by itself, and what the values it was made of are ([`own_roots`]).
    pub own: Rc<Roots>,
    pub holders: Rc<Roots>,
    /// The expressions that read each value asked about out of what holds it.
    through: FxHashMap<LocalId, Vec<usize>>,
}

struct Loop {
    from: usize,
    to: usize,
    /// The locals declared in it.
    made: FxHashSet<LocalId>,
}

impl Uses {
    pub fn new(cx: &mut Ctx, f: &FnDef, memo: &mut Memo) -> Uses {
        let mut u = Uses {
            calls: FxHashMap::default(),
            reads: FxHashMap::default(),
            loops: vec![],
            places: vec![],
            frozen: FxHashSet::default(),
            own: Rc::default(),
            holders: Rc::default(),
            through: FxHashMap::default(),
        };
        let mut lets = vec![];
        walk::block(
            &f.body.block,
            &mut Walk {
                cx,
                n: 0,
                u: &mut u,
                lets: &mut lets,
            },
        );
        u.own = Rc::new(own_roots(cx, f, &lets, true, memo));
        u.holders = Rc::new(own_roots(cx, f, &lets, false, memo));
        u
    }

    /// Does the body freeze the object `l` is (`Object.freeze(l)`)?
    pub fn freezes(&self, l: LocalId) -> bool {
        self.frozen.contains(&l)
    }

    /// Is local `l` used after the call at `at`: later in the body, or in the next turn of the loop
    /// around the call, when it was made outside of that? `whole`: the task was given the value
    /// itself, not an element of it, of which the next turn may give another
    /// (`spawn(run(jobs[i]))`).
    pub fn after(&self, l: LocalId, at: Span, whole: bool) -> Option<Used> {
        let &(from, to) = self.calls.get(&at)?;
        let reads = self.reads.get(&l)?;
        if reads.last().is_some_and(|&r| r > to) {
            return Some(Used::After);
        }
        let again = |x: &Loop| {
            let inside = |n: usize| x.from <= n && n < x.to;
            inside(from) && !x.made.contains(&l) && reads.iter().any(|&r| inside(r))
        };
        (whole && self.loops.iter().any(again)).then_some(Used::NextTurn)
    }

    /// Is the value of local `l` read after the call at `at` by another name (`const ys = xs;`), or
    /// out of what holds it (`jobs.push(job)`, then `jobs[0].out` or `jobs.map((j) => j.out)`)?
    pub fn through(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        l: LocalId,
        at: Span,
        memo: &mut Memo,
    ) -> bool {
        let Some(&(_, to)) = self.calls.get(&at) else {
            return false;
        };
        if !self.through.contains_key(&l) {
            if self.through.len() >= MAX_THROUGH {
                return false;
            }
            let found = self.find_through(cx, f, l, memo);
            self.through.insert(l, found);
        }
        self.through[&l].last().is_some_and(|&r| r > to)
    }

    fn find_through(&self, cx: &mut Ctx, f: &FnDef, l: LocalId, memo: &mut Memo) -> Vec<usize> {
        let ty = f.body.locals[l.0 as usize].ty;
        let roots = Roots::from_iter([(l, (Root { local: l, ty }, true))]);
        let taint = reached_locals(cx, f, &roots, memo);
        if taint.len() < 2 {
            return vec![];
        }
        let mut out = vec![];
        for (n, e) in &self.places {
            let itself = matches!(e.kind, E::Local(x, _) if x == l);
            let part = !itself
                && !plain(cx, e.ty)
                && reaches(cx, e, &taint, memo).is_some_and(|(_, direct)| direct);
            if part || gives_part(cx, e, ty, &taint, memo) {
                out.push(*n);
            }
        }
        out
    }
}

/// Does call `e` give a part of the value `taint` follows, of type `root`, to a closure it is given
/// (`jobs.map((j) => j.out)`)?
fn gives_part(
    cx: &mut Ctx,
    e: &Expr,
    root: crate::hir::TyId,
    taint: &Roots,
    memo: &mut Memo,
) -> bool {
    let E::Call { args, .. } = &e.kind else {
        return false;
    };
    let closures: Vec<_> = (args.iter())
        .filter_map(|a| match a.kind {
            E::Closure(k) => Some(k),
            _ => None,
        })
        .collect();
    if closures.is_empty() || !args.iter().any(|a| reaches(cx, a, taint, memo).is_some()) {
        return false;
    }
    for k in closures {
        let params: Vec<_> = match &cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => (k.params.iter().skip(k.captures.len()))
                .map(|p| k.body.locals[p.local.0 as usize].ty)
                .collect(),
            _ => vec![],
        };
        if params.into_iter().any(|t| is_part(cx, t, root, memo)) {
            return true;
        }
    }
    false
}

/// A local a body declares.
struct Let {
    local: LocalId,
    /// With a container without anything in it (`[]`, `new Map()`).
    empty: bool,
    /// The locals its value is made with.
    of: Vec<LocalId>,
}

/// The locals of `f` with the value each is, or is a part of: a parameter, or a local given a value
/// of unknown origin, is its own, and one given a new value too when `own`, else a holder of the
/// one it was made of.
fn own_roots(cx: &mut Ctx, f: &FnDef, lets: &[Let], own: bool, memo: &mut Memo) -> Roots {
    let itself = |cx: &mut Ctx, l: LocalId| {
        let ty = f.body.locals[l.0 as usize].ty;
        (!plain(cx, ty)).then_some((l, (Root { local: l, ty }, true)))
    };
    let mut roots: Roots = FxHashMap::default();
    for p in &f.params {
        roots.extend(itself(cx, p.local));
    }
    // A number or a string is nothing's part.
    let lets: Vec<&Let> = (lets.iter())
        .filter(|x| !plain(cx, f.body.locals[x.local.0 as usize].ty))
        .collect();
    // A container made empty is what is put in it later (`jobs.push(job)`): looked at last.
    for empty in [false, true] {
        for round in 0.. {
            let taint = reached_locals(cx, f, &roots, memo);
            let open: FxHashSet<LocalId> = (lets.iter())
                .filter(|x| x.empty == empty && !roots.contains_key(&x.local))
                .filter(|x| taint.get(&x.local).is_none_or(|t| own && !t.1))
                .map(|x| x.local)
                .collect();
            // First those made of nothing that is still open: a local computed from another one is a
            // part of that.
            let ready = |x: &&&Let| {
                let waits = x.of.iter().any(|l| *l != x.local && open.contains(l));
                open.contains(&x.local) && (!waits || round >= MAX_ROUNDS)
            };
            let before = roots.len();
            for x in lets.iter().filter(ready) {
                roots.extend(itself(cx, x.local));
            }
            if roots.len() == before {
                break;
            }
        }
    }
    reached_locals(cx, f, &roots, memo)
}

struct Walk<'a, 'c> {
    cx: &'a Ctx<'c>,
    /// The expressions seen so far.
    n: usize,
    u: &'a mut Uses,
    lets: &'a mut Vec<Let>,
}

/// How many expressions there are in what `walk` goes through.
fn count(walk: impl FnOnce(&mut dyn Visit)) -> usize {
    struct Count(usize);
    impl Visit for Count {
        fn expr(&mut self, _: &Expr) {
            self.0 += 1;
        }
    }
    let mut c = Count(0);
    walk(&mut c);
    c.0
}

/// The locals the statements of a loop's body declare.
struct Declared<'a>(&'a mut Vec<LocalId>);

impl Visit for Declared<'_> {
    fn stmt(&mut self, s: &Stmt) {
        declared(s, self.0);
    }
}

fn freezes(e: &Expr) -> Option<&[Expr]> {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Freeze),
            args,
        } => Some(args),
        _ => None,
    }
}

impl Visit for Walk<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let mut own = vec![];
        declared(s, &mut own);
        let (first, body) = match &s.kind {
            S::While { cond, body, .. } => (count(|v| walk::expr(cond, v)), body),
            S::ForOf { iter, body, .. } => (count(|v| walk::expr(iter, v)), body),
            S::Let {
                init: Some(e),
                local,
            } => {
                if freezes(unshared(e)).is_some() {
                    self.u.frozen.insert(*local);
                }
                self.lets.push(Let {
                    local: *local,
                    empty: empty(self.cx, e),
                    of: locals_of(self.cx, e),
                });
                return;
            }
            _ => {
                let of = match &s.kind {
                    S::LetPat { init, .. } => locals_of(self.cx, init),
                    _ => vec![],
                };
                self.lets.extend(own.into_iter().map(|local| Let {
                    local,
                    empty: false,
                    of: of.clone(),
                }));
                return;
            }
        };
        let iter = match &s.kind {
            S::ForOf { iter, .. } => locals_of(self.cx, iter),
            _ => vec![],
        };
        self.lets.extend(own.iter().map(|&local| Let {
            local,
            empty: false,
            of: iter.clone(),
        }));
        let from = self.n + first;
        walk::block(body, &mut Declared(&mut own));
        self.u.loops.push(Loop {
            from,
            to: from + count(|v| walk::block(body, v)),
            made: own.into_iter().collect(),
        });
    }

    fn expr(&mut self, e: &Expr) {
        let n = self.n;
        self.n += 1;
        for l in read_by(self.cx, e) {
            self.u.reads.entry(l).or_default().push(n);
        }
        if let Some(args) = freezes(e) {
            for a in args {
                if let E::Local(l, _) = unshared(a).kind {
                    self.u.frozen.insert(l);
                }
            }
        }
        let call = matches!(e.kind, E::Call { .. });
        if call && !self.u.calls.contains_key(&e.span) {
            let to = n + count(|v| walk::expr(e, v)) - 1;
            self.u.calls.insert(e.span, (n, to));
        }
        if call || matches!(e.kind, E::Local(..) | E::Field { .. } | E::Index { .. }) {
            self.u.places.push((n, e.clone()));
        }
    }
}

/// The local `e` is, or those the closure it makes captures.
fn read_by(cx: &Ctx, e: &Expr) -> Vec<LocalId> {
    match &e.kind {
        E::Local(l, _) => vec![*l],
        E::Closure(k) => match &cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => k.captures.iter().map(|c| c.outer).collect(),
            _ => vec![],
        },
        _ => vec![],
    }
}

fn locals_of(cx: &Ctx, e: &Expr) -> Vec<LocalId> {
    struct Reads<'a, 'c>(&'a Ctx<'c>, Vec<LocalId>);
    impl Visit for Reads<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            self.1.extend(read_by(self.0, e));
        }
    }
    let mut v = Reads(cx, vec![]);
    walk::expr(e, &mut v);
    v.1
}

fn empty(cx: &Ctx, e: &Expr) -> bool {
    match &unshared(e).kind {
        E::ArrayLit(xs) => xs.is_empty(),
        E::New { def, .. } => {
            let library = cx.adt(*def).is_some_and(|a| cx.scopes[a.module].is_library);
            library && locals_of(cx, e).is_empty()
        }
        _ => false,
    }
}
