//! An async closure that a lock's callback calls and that uses the locked value. Its body runs under the lock up to its
//! first `await`, on the value itself (`g.n++` counts), and without the lock from there on. So just before the first
//! statement that waits, all that the closure has of the value (what it captured, and its own variables that reach into
//! it) is replaced by one copy, and it lets go of the value there. That statement and what comes after it see the
//! copy: nothing that is evaluated before an `await` in it is of the value.
//!
//! A statement waits that has an `await` in it, or that starts something that runs later: a promise, a generator. The
//! branches of an `if`, blocks and the parts of a `try` are looked into; a loop is one statement.
//!
//! Where that can't be told (a variable without a value yet, a closure that captured the value), the whole closure gets a
//! copy where it is made (`super::own_copies`).

use velt_common::Span;

use super::regions::{pat_locals, Regions, IN, MOVED};
use super::stores::wrap;
use super::summary::{outer_mode, Summaries};
use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalDef, LocalId, PassMode, Stmt,
    StmtKind as S, TyKind, UseMode,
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
    pub(super) changes: Vec<(String, Span)>,
    pub(super) at: Option<Span>,
}

/// Gives async closure `d`, whose body is `f`, its copy (module docs).
pub(super) fn split(
    cx: &mut Ctx,
    r: &Regions,
    s: &Summaries,
    d: DefId,
    f: &mut FnDef,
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
        first: None,
        not: None,
    };
    visit_ref::block(&f.body.block, &mut Names(r, &mut w.used));
    w.block(&mut f.body.block, has, true);
    let Waits {
        locals, first, not, ..
    } = w;
    f.body.locals = locals;
    if let Some(not) = not {
        return Err(not);
    }
    let Some(at) = first else {
        return Ok(Left::default());
    };
    let mut changes = Changes {
        from: at,
        found: vec![],
    };
    visit_ref::block(&f.body.block, &mut changes);
    let named = changes.found.into_iter().filter(|(l, _)| inside(*l));
    let changes = named.map(|(l, at)| (f.body.locals[l.0 as usize].name.clone(), at));
    Ok(Left {
        changes: changes.collect(),
        at: Some(at),
    })
}

struct Waits<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    r: &'a Regions,
    s: &'a Summaries,
    d: DefId,
    locals: Vec<LocalDef>,
    /// The first statement that waits.
    first: Option<Span>,
    /// Where each variable is named.
    used: Vec<(LocalId, Span)>,
    not: Option<Not>,
}

impl Waits<'_, '_> {
    /// Looks through `b`, where the variables `has` reach into the value. `sure`: nothing was copied yet, on any way.
    /// Whether all ways through `b` have the copy at its end.
    fn block(&mut self, b: &mut Block, mut has: Vec<LocalId>, sure: bool) -> bool {
        let mut sure = sure;
        let mut i = 0;
        while i < b.stmts.len() {
            if !self.waits(|v| visit_ref::stmt(&b.stmts[i], v)) {
                self.declares(&b.stmts[i], &mut has);
                i += 1;
                continue;
            }
            let (done, went_in) = self.parts(&mut b.stmts[i], &has, sure);
            if went_in {
                if done {
                    return true;
                }
                sure = false;
                self.declares(&b.stmts[i], &mut has);
                i += 1;
                continue;
            }
            let at = b.stmts[i].span;
            let copies = self.copies(at, &has, sure);
            b.stmts.splice(i..i, copies);
            return true;
        }
        let value = b.value.as_deref();
        if let Some(at) = value.map(|e| e.span) {
            if self.waits(|v| visit_ref::expr(b.value.as_deref().expect("ICE: it has one"), v)) {
                let copies = self.copies(at, &has, sure);
                b.stmts.extend(copies);
                return true;
            }
        }
        false
    }

    /// Looks into the parts of `s`, which waits: whether all ways through it have the copy, and whether it has such
    /// parts.
    fn parts(&mut self, s: &mut Stmt, has: &[LocalId], sure: bool) -> (bool, bool) {
        match &mut s.kind {
            S::If { cond, then, els } if !self.waits(|v| visit_ref::expr(cond, v)) => {
                let a = self.block(then, has.to_vec(), false);
                let b = (els.as_mut()).is_some_and(|b| self.block(b, has.to_vec(), false));
                (a && b, true)
            }
            S::Block(b) => (self.block(b, has.to_vec(), sure), true),
            // (A `catch` may come from before the copy or after it.)
            S::Try {
                body,
                catch,
                finally,
            } => {
                let a = self.block(body, has.to_vec(), false);
                let b = (catch.as_mut()).is_none_or(|(_, b)| self.block(b, has.to_vec(), false));
                let c = (finally.as_mut()).is_some_and(|b| self.block(b, has.to_vec(), false));
                (a && b && catch.is_some() || c, true)
            }
            _ => (false, false),
        }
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
            let f = matches!(
                self.cx.ty.kind(ty),
                TyKind::FnPtr { .. } | TyKind::Closure(_)
            );
            if kept || f || !self.cx.is_shared_value(ty) {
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

    /// The statements that replace what the variables `has` hold by one copy, before the statement at `at`. One that is
    /// named no more lets go of it: with a value that can't be copied that is all there is to do.
    fn copies(&mut self, at: Span, has: &[LocalId], sure: bool) -> Vec<Stmt> {
        let named = |l: LocalId| self.used.iter().any(|(x, s)| *x == l && s.hi > at.lo);
        let (mut has, gone): (Vec<_>, Vec<_>) = has.iter().partition(|l| named(**l));
        let mut stmts = vec![];
        for l in gone {
            // (On a way where it may have been let go of before, it gets a copy.)
            match sure {
                true => stmts.push(Stmt {
                    kind: S::Expr(self.local(l, at, UseMode::Move)),
                    span: at,
                }),
                false => has.push(l),
            }
        }
        for &l in &has {
            let ty = self.locals[l.0 as usize].ty;
            if self.cx.owns_uncopyable(ty) || self.cx.holds_promise(ty) {
                self.not = self.not.or(Some(Not::Uncopyable));
            }
        }
        stmts.extend(self.copied(at, &has));
        stmts
    }

    fn copied(&mut self, at: Span, has: &[LocalId]) -> Vec<Stmt> {
        if self.first.is_none_or(|f| at.lo < f.lo) {
            self.first = Some(at);
        }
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
        let t = LocalId(self.locals.len() as u32);
        let mut def = self.locals[has[0].0 as usize].clone();
        (def.name, def.ty, def.mutable) = ("<copy>".to_string(), ty, false);
        self.locals.push(def);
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
        v.found
            || v.calls
                .iter()
                .any(|(ty, callee, at)| self.starts(*ty, callee, *at))
    }

    fn starts(&mut self, ty: crate::hir::TyId, callee: &Option<Callee>, at: Span) -> bool {
        if self.cx.holds_promise(ty) {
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
                let of = self.s.dispatch.targets(at);
                of.is_empty() || of.iter().any(|t| promises(t.0) || later(self.cx, t.0))
            }
            None => false,
        }
    }
}

/// The calls in a part of a body, with what they give, and whether it awaits.
struct Later {
    calls: Vec<(crate::hir::TyId, Option<Callee>, Span)>,
    found: bool,
}

impl Visit for Later {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(_) => self.found = true,
            E::Call { callee, .. } => self.calls.push((e.ty, Some(callee.clone()), e.span)),
            E::New { .. } => self.calls.push((e.ty, None, e.span)),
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

/// The changes from a place on of what variables hold.
struct Changes {
    from: Span,
    found: Vec<(LocalId, Span)>,
}

impl Visit for Changes {
    fn expr(&mut self, e: &Expr) {
        if e.span.lo < self.from.lo {
            return;
        }
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let whole = matches!(place.kind, E::Local(..));
                if let (false, Some(l)) = (whole, place_root(place)) {
                    self.found.push((l, e.span));
                }
            }
            E::Call { args, .. } => {
                let changed = (args.iter()).filter(|a| outer_mode(a) == Some(UseMode::BorrowMut));
                self.found
                    .extend(changed.filter_map(place_root).map(|l| (l, e.span)));
            }
            _ => {}
        }
    }
}
