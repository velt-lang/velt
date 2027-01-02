//! An async closure that a lock's callback calls and that uses the locked value. Its body runs under the lock up to where
//! it first waits, on the value itself (`g.n++` counts), and without the lock from there on. So there, all that the
//! closure has of the value (what it captured, and its own variables that reach into it) is replaced by one copy, and it
//! lets go of the value.
//!
//! It waits at an `await`: what that waits for is evaluated first (`await say(g.n++)`), then the copy is made. A call that
//! starts something with the value that runs later, a promise or a generator, gets what it is given from the copy, which
//! is made before the call; plain values that it is given are evaluated before that. Where something evaluated earlier is
//! kept for after the `await` (`f(g.list, await p)`), the copy is made before the statement.
//!
//! The branches of an `if` and a `switch`, blocks, loops and the parts of a `try` are looked into. The copy is
//! made once: where it may have been made before, a variable tells. A loop over a part of the value is one statement.
//!
//! Where that can't be told (a variable without a value yet, a closure of its own that is used after it waited and
//! changes the value), the whole closure gets a copy where it is made (`super::own_copies`).

mod walk;

use velt_common::Span;

use super::own_copies::By;
use super::regions::{pat_locals, Regions, IN, MOVED};
use super::stores::{unshared, wrap};
use super::summary::{outer_mode, Summaries};
use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalDef, LocalId, PassMode,
    Stmt, StmtKind as S, TyId, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

/// Why a closure can't be given its copy on the way.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Not {
    /// It gets one where it is made.
    Whole,
    /// The value can't be copied.
    Uncopyable,
}

/// Where a closure lets go of the value: what it changes after that, by variable, and the place.
#[derive(Default)]
pub(super) struct Left {
    pub(super) changes: Vec<(String, Span, By)>,
    pub(super) at: Option<Span>,
}

/// What is known of the functions of the bodies.
pub(super) struct Known<'a> {
    /// May a variable that is a function have a copy: it changes nothing that it captured?
    pub(super) fixed: &'a dyn Fn(LocalId) -> bool,
    /// Is this variable a closure of the bodies, or this closure one, of which each async one gets a copy where it first
    /// waits?
    pub(super) own: &'a dyn Fn(Result<LocalId, DefId>) -> bool,
}

/// Gives async closure `d`, whose body is `f`, its copy (module docs).
pub(super) fn split(
    cx: &mut Ctx,
    r: &Regions,
    s: &Summaries,
    d: DefId,
    f: &mut FnDef,
    known: &Known,
) -> Result<Left, Not> {
    let inside = |l: LocalId| r.get(d, l) & (IN | MOVED) != 0;
    let mut has = vec![];
    for k in &f.captures {
        let x = &f.body.locals[k.inner.0 as usize];
        if !inside(k.inner) || !cx.is_shared_value(x.ty) || cx.is_string_value(x.ty) {
            continue;
        }
        if x.boxed || x.weak || !matches!(k.mode, PassMode::Owned) {
            return Err(Not::Whole);
        }
        has.push(k.inner);
    }
    if has.is_empty() {
        return Ok(Left::default());
    }
    let mut w = Waits {
        cx,
        r,
        s,
        d,
        locals: std::mem::take(&mut f.body.locals),
        used: vec![],
        points: vec![],
        round: None,
        copied: None,
        captured: has.clone(),
        beside: vec![],
        known,
        not: None,
    };
    visit_ref::block(&f.body.block, &mut Names(r, &mut w.used));
    w.block(&mut f.body.block, has, true);
    if let Some(l) = w.copied {
        let (span, init) = (f.body.block.span, w.truth(false, f.body.block.span));
        let kind = S::Let {
            local: l,
            init: Some(init),
        };
        f.body.block.stmts.insert(0, Stmt { kind, span });
    }
    let Waits {
        locals,
        points,
        not,
        ..
    } = w;
    f.body.locals = locals;
    if let Some(not) = not {
        return Err(not);
    }
    let Some(at) = points.iter().map(|p| p.at).min_by_key(|a| a.lo) else {
        return Ok(Left::default());
    };
    let through = |g: DefId| {
        let info = cx.fn_info(g);
        match cx.scopes[info.module].is_std {
            true => 0,
            false => info.modified_params,
        }
    };
    let mut changes = Changes {
        points,
        through: &through,
        found: vec![],
    };
    visit_ref::block(&f.body.block, &mut changes);
    // (Stepping an iterator, or what a loop keeps of its own, is no change of the value.)
    let iterators = ["MapIterator", "SetIterator", "IteratorHelper"].map(|n| cx.prelude_adt(n));
    let steps = |l: LocalId| {
        let x = &f.body.locals[l.0 as usize];
        let of = |d: DefId| iterators.contains(&Some(d)) || cx.generator_class() == Some(d);
        x.name.starts_with('<') || matches!(cx.ty.kind(x.ty), TyKind::Adt(d, _) if of(*d))
    };
    let found = changes.found.into_iter();
    let named = found.filter(|(l, ..)| inside(*l) && !steps(*l));
    let changes = named.map(|(l, at, by)| (f.body.locals[l.0 as usize].name.clone(), at, by));
    Ok(Left {
        changes: changes.collect(),
        at: Some(at),
    })
}

/// A copy made: the place to show, and what comes after it, but for the other branches (`not`). In a loop that is all of
/// it; what is before `first` comes after it in the next turn.
struct Point {
    at: Span,
    first: u32,
    from: u32,
    until: u32,
    not: Vec<Span>,
}

struct Waits<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    r: &'a Regions,
    s: &'a Summaries,
    d: DefId,
    locals: Vec<LocalDef>,
    points: Vec<Point>,
    /// The loop that is looked into, the outermost one.
    round: Option<Span>,
    /// Tells whether the copy is made.
    copied: Option<LocalId>,
    captured: Vec<LocalId>,
    /// The branches beside those that are looked into.
    beside: Vec<Span>,
    known: &'a Known<'a>,
    /// Where each variable is named.
    used: Vec<(LocalId, Span)>,
    not: Option<Not>,
}

impl Waits<'_, '_> {
    fn truth(&self, b: bool, span: Span) -> Expr {
        Expr {
            kind: E::Lit(Lit::Bool(b)),
            ty: self.cx.ty.bool_,
            span,
        }
    }

    fn new_local(&mut self, name: &str, ty: TyId) -> LocalId {
        let t = LocalId(self.locals.len() as u32);
        // (One that is a plain variable: a captured one.)
        let mut def = self.locals[self.captured[0].0 as usize].clone();
        (def.name, def.ty, def.mutable) = (name.to_string(), ty, false);
        self.locals.push(def);
        t
    }

    /// May `e` be, or have, something of the value?
    fn of_value(&mut self, e: &Expr) -> bool {
        self.r.mentions(self.cx, self.d, e) & (IN | MOVED) != 0
    }

    /// The variables that `s` declares and that reach into the value.
    fn declares(&mut self, s: &Stmt, has: &mut Vec<LocalId>) {
        let mut ls = vec![];
        match &s.kind {
            S::Let { local, init } => {
                if init.is_none() && !self.promise(*local) && self.reaches(*local) {
                    self.not = Some(Not::Whole);
                }
                ls.push(*local);
            }
            S::LetPat { pat, .. } => pat_locals(pat, &mut ls),
            _ => {}
        }
        for l in ls {
            if self.promise(l) || !self.reaches(l) {
                continue;
            }
            let x = &self.locals[l.0 as usize];
            let (ty, kept) = (x.ty, x.boxed || x.weak || x.cursor);
            if kept || !self.cx.is_shared_value(ty) {
                self.not = Some(Not::Whole);
            }
            has.push(l);
        }
    }

    /// Is variable `l` a promise, or one or nothing? It uses copies, from where it was started.
    fn promise(&self, l: LocalId) -> bool {
        let ty = self.locals[l.0 as usize].ty;
        let core = self.cx.ty.core(ty).unwrap_or(ty);
        matches!(self.cx.ty.kind(core), TyKind::Promise(..))
    }

    fn reaches(&mut self, l: LocalId) -> bool {
        let ty = self.locals[l.0 as usize].ty;
        let counted = !self.cx.is_copy(ty) && !self.cx.is_string_value(ty);
        counted && self.r.get(self.d, l) & (IN | MOVED) != 0
    }

    /// The statements that replace what the variables `has` hold by one copy, at `at`; `from`: where what comes after
    /// them starts. One that is named no more lets go of it: with a value that can't be copied that is all there is to
    /// do.
    fn copies(&mut self, at: Span, from: u32, has: &[LocalId], sure: bool) -> Vec<Stmt> {
        let first = from;
        let from = self.round.map_or(from, |r| r.lo);
        self.points.push(Point {
            at,
            first,
            from,
            until: u32::MAX,
            not: vec![],
        });
        let beside = |s: &Span| self.beside.iter().any(|b| b.lo <= s.lo && s.hi <= b.hi);
        let named = |l: LocalId| {
            let mut of = self.used.iter().filter(|(x, _)| *x == l);
            of.any(|(_, s)| s.hi > from && !beside(s))
        };
        let (has, gone): (Vec<_>, Vec<_>) = has.iter().partition(|l| named(**l));
        let gone = gone.into_iter().map(|l| Stmt {
            kind: S::Expr(self.local(l, at, UseMode::Move)),
            span: at,
        });
        let mut stmts: Vec<Stmt> = gone.collect();
        for &l in &has {
            let ty = self.locals[l.0 as usize].ty;
            let f = matches!(
                self.cx.ty.kind(ty),
                TyKind::FnPtr { .. } | TyKind::Closure(_)
            );
            if f && !(self.known.fixed)(l) {
                self.not = self.not.or(Some(match self.captured.contains(&l) {
                    true => Not::Uncopyable,
                    false => Not::Whole,
                }));
            } else if self.cx.owns_uncopyable(ty) || self.cx.holds_promise(ty) {
                self.not = self.not.or(Some(Not::Uncopyable));
            }
        }
        stmts.extend(self.copied(at, &has));
        if sure {
            return stmts;
        }
        let copied = self.copied.unwrap_or_else(|| {
            let l = self.new_local("<copied>", self.cx.ty.bool_);
            self.locals[l.0 as usize].mutable = true;
            l
        });
        self.copied = Some(copied);
        let yes = self.truth(true, at);
        stmts.push(self.assign(copied, yes, at));
        let empty = Block {
            stmts: vec![],
            value: None,
            span: at,
        };
        vec![Stmt {
            kind: S::If {
                cond: Box::new(self.local(copied, at, UseMode::Copy)),
                then: empty.clone(),
                els: Some(Box::new(Block { stmts, ..empty })),
            },
            span: at,
        }]
    }

    fn copied(&mut self, at: Span, has: &[LocalId]) -> Vec<Stmt> {
        let share = |w: &Self, l: LocalId| {
            let mut e = w.local(l, at, UseMode::Borrow);
            wrap(&mut e, Intrinsic::Share);
            e
        };
        if has.is_empty() {
            return vec![];
        }
        for &l in has {
            self.locals[l.0 as usize].mutable = true;
        }
        if let [l] = has {
            let mut value = share(self, *l);
            wrap(&mut value, Intrinsic::Transfer);
            return vec![self.assign(*l, value, at)];
        }
        // Together, so that what two of them share they share in the copy too.
        let tys = has.iter().map(|l| self.locals[l.0 as usize].ty).collect();
        let ty = self.cx.ty.intern(TyKind::Tuple(tys));
        let mut all = Expr {
            kind: E::Tuple(has.iter().map(|l| share(self, *l)).collect()),
            ty,
            span: at,
        };
        wrap(&mut all, Intrinsic::Transfer);
        let t = self.new_local("<copy>", ty);
        let mut stmts = vec![Stmt {
            kind: S::Let {
                local: t,
                init: Some(all),
            },
            span: at,
        }];
        for (i, &l) in has.iter().enumerate() {
            let mut part = Expr {
                kind: E::Field {
                    base: Box::new(self.local(t, at, UseMode::Borrow)),
                    index: i as u32,
                    mode: UseMode::Borrow,
                },
                ty: self.locals[l.0 as usize].ty,
                span: at,
            };
            wrap(&mut part, Intrinsic::Share);
            stmts.push(self.assign(l, part, at));
        }
        vec![Stmt {
            kind: S::Block(Block {
                stmts,
                value: None,
                span: at,
            }),
            span: at,
        }]
    }

    fn local(&self, l: LocalId, span: Span, mode: UseMode) -> Expr {
        Expr {
            kind: E::Local(l, mode),
            ty: self.locals[l.0 as usize].ty,
            span,
        }
    }

    fn assign(&self, l: LocalId, value: Expr, span: Span) -> Stmt {
        let place = Box::new(self.local(l, span, UseMode::BorrowMut));
        Stmt {
            kind: S::Expr(Expr {
                kind: E::Assign {
                    place,
                    value: Box::new(value),
                },
                ty: self.cx.ty.unit,
                span,
            }),
            span,
        }
    }

    /// Is there an `await` in what `walk` goes through, or something that runs later?
    fn waits(&mut self, walk: impl FnOnce(&mut Later)) -> bool {
        let mut v = Later {
            calls: vec![],
            found: false,
        };
        walk(&mut v);
        v.found || v.calls.iter().any(|e| self.starts(e))
    }

    /// Does this call or `new` start something with the value that runs later?
    fn starts(&mut self, e: &Expr) -> bool {
        let (callee, args) = match &e.kind {
            E::Call { callee, args } => (Some(callee), args),
            E::New { args, .. } => (None, args),
            _ => return false,
        };
        let mut given = args.iter().any(|a| self.of_value(a));
        if let Some(Callee::Indirect(f)) = callee {
            // (What closures known here start they give copies, or have copies of their own.)
            let named = self.r.named.get(&f.span);
            let known = self.r.resolved.contains(&f.span) && named.is_none_or(Vec::is_empty);
            let own = match unshared(f).kind {
                E::Local(l, _) => (self.known.own)(Ok(l)),
                E::Closure(n) => (self.known.own)(Err(n)),
                _ => false,
            };
            given |= !known && !own && self.of_value(f);
        }
        if !given {
            return matches!(callee, Some(Callee::Intrinsic(Intrinsic::Yield)));
        }
        if self.cx.holds_promise(e.ty) {
            return true;
        }
        let promises = |g: DefId| self.s.get(g).is_some_and(|s| s.promises != 0);
        let later = |cx: &Ctx, g: DefId| {
            let info = cx.fn_info(g);
            info.is_async || info.is_generator
        };
        match callee {
            Some(Callee::Def(g, _)) => promises(*g) || later(self.cx, *g),
            Some(Callee::Intrinsic(i)) => matches!(i, Intrinsic::Spawn | Intrinsic::Yield),
            // What a function value or a method not known here does isn't told.
            Some(Callee::Indirect(_)) => true,
            Some(_) => {
                let of = self.s.dispatch.targets(e.span);
                of.is_empty() || of.iter().any(|t| promises(t.0) || later(self.cx, t.0))
            }
            None => false,
        }
    }
}

/// The calls in a part of a body, and whether it awaits.
struct Later {
    calls: Vec<Expr>,
    found: bool,
}

impl Visit for Later {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(_) => self.found = true,
            E::Call { .. } | E::New { .. } => self.calls.push(e.clone()),
            _ => {}
        }
    }
}

/// The variables named, by a closure that captures them too.
struct Names<'a>(&'a Regions, &'a mut Vec<(LocalId, Span)>);

impl Visit for Names<'_> {
    fn expr(&mut self, e: &Expr) {
        match e.kind {
            E::Local(l, _) => self.1.push((l, e.span)),
            E::Closure(n) => {
                let of = self.0.captures(n).into_iter();
                self.1.extend(of.map(|l| (l, e.span)));
            }
            _ => {}
        }
    }
}

/// The changes of what variables hold that come after a copy.
struct Changes<'a> {
    points: Vec<Point>,
    /// The parameters that a function of the program changes something of.
    through: &'a dyn Fn(DefId) -> u64,
    found: Vec<(LocalId, Span, By)>,
}

impl Visit for Changes<'_> {
    fn expr(&mut self, e: &Expr) {
        let (lo, hi) = (e.span.lo, e.span.hi);
        let after = |p: &&Point| {
            let other = p.not.iter().any(|s| s.lo <= lo && hi <= s.hi);
            hi > p.from && lo < p.until && !other
        };
        let mut of = self.points.iter().filter(after).peekable();
        if of.peek().is_none() {
            return;
        }
        let by = match of.all(|p| hi <= p.first) {
            true => By::NextTurn,
            false => By::Promise,
        };
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let whole = matches!(place.kind, E::Local(..));
                if let (false, Some(l)) = (whole, place_root(place)) {
                    self.found.push((l, e.span, by));
                }
            }
            E::Call { callee, args } => {
                let through = match callee {
                    Callee::Def(g, _) => (self.through)(*g),
                    _ => 0,
                };
                for (i, a) in args.iter().enumerate() {
                    let changed = outer_mode(a) == Some(UseMode::BorrowMut)
                        || i < 64 && through & (1 << i) != 0;
                    if let (true, Some(l)) = (changed, place_root(unshared(a))) {
                        self.found.push((l, e.span, by));
                    }
                }
            }
            _ => {}
        }
    }
}
