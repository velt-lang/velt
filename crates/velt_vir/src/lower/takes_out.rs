//! Which closures a `read` callback makes run as its own code (`Work::ReadOwn`, closure.rs
//! `inner`): only those that take an element out of a container they captured (`out.shift()`,
//! `out.pop()`, `out.splice(…)`, which is std's `[ARRAY_CUT]` as a statement) and drop it there
//! (`n += out.shift()!.length`), which the
//! `Work::Checked` code a closure otherwise gets leaves counted in read mode (#3126). One that
//! puts what it took back (`const e = out.pop()!; out.unshift(e)`), or takes nothing out, keeps
//! the `Checked` code, which runs it right (and without read mode's deferred frees each read).
//! One that keeps a closure in a container it captured (`fs.push(() => take())`) runs as the
//! callback's own code too: read mode hands that closure's env, and the caller's objects in it,
//! over once, however many closures share it. So does one that changes a variable of the
//! caller's (takes_out/captured_stores.rs).

mod captured_stores;
mod gives;
pub(super) use gives::Gives;

use super::whole::Whole;
use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId, StmtKind as S};

/// Does closure `def` run as the `read` callback's own code: it takes an element out of a
/// container it captured and drops it, or it keeps a closure in one (`fs.push(() => take())`,
/// `o.f = take`), whose env read mode hands over once however many closures share it
/// (glue/transfer_env.rs), where the `Checked` code would hand the caller's objects uncounted.
/// `scalar`: whether a value of a type is a known scalar (a number, a boolean or a string); a
/// kept closure whose every capture is one (or a closure the body made and never assigns
/// again, followed into its own captures) hands over nothing uncounted, and the `Checked` code
/// runs it right. So does one of the caller's variables whose value can't be a lock-set object
/// itself (`scalar` is given the variable of the function making `def` that the capture comes
/// from, when it is one `def` captured). Any other capture (an object, an interface value, a
/// type parameter's) routes the closure, without asking what it may reach.
pub(super) fn runs_own(
    hir: Whole<'_>,
    def: DefId,
    mut scalar: impl FnMut(Option<LocalId>, velt_sema::hir::TyId) -> bool,
) -> bool {
    scan(hir, def).is_some_and(|s| {
        let mut seen = FxHashSet::default();
        s.drops() || (s.kept.iter()).any(|&k| s.env_reaches(k, &mut scalar, &mut seen))
    })
}

impl super::FnLower<'_, '_> {
    /// [`runs_own`] of closure `def`.
    pub(super) fn runs_own(&mut self, def: DefId) -> bool {
        if self.changes_callers(def) {
            return true;
        }
        let hir = self.cx.hir;
        runs_own(hir, def, |from, t| {
            self.scalar(t) || from.is_some_and(|l| self.caller_capture(l)) && self.never_lock_set(t)
        })
    }

    /// The same of closure `def` that code outside read mode makes, in a `read` callback that
    /// calls it: all it captured is the caller's.
    pub(super) fn runs_as_callers(&mut self, def: DefId) -> bool {
        if self.changes_captured(def) {
            return true;
        }
        let hir = self.cx.hir;
        runs_own(hir, def, |from, t| {
            self.scalar(t) || from.is_some() && self.never_lock_set(t)
        })
    }

    fn scalar(&self, t: hir::TyId) -> bool {
        matches!(
            self.cx.kind(t),
            hir::TyKind::Int(_) | hir::TyKind::Float(_) | hir::TyKind::Bool | hir::TyKind::Str
        )
    }

    /// Can a value of `ty` not be a lock-set object itself: an object of a counted class
    /// outside the lock set, or an interface value only classes outside it implement (none of
    /// them generic), or an option of one? (What such an object holds is the caller's, counted.)
    fn never_lock_set(&mut self, ty: velt_sema::hir::TyId) -> bool {
        match self.cx.kind(ty) {
            hir::TyKind::Option(e, _) => self.never_lock_set(e),
            // A record or a tuple of such values, or of values that reach no lock-set object.
            hir::TyKind::Adt(..) | hir::TyKind::Tuple(_) if self.inline_parts(ty) => {
                let tys = self.cx.part_types(ty);
                (tys.into_iter()).all(|t| !self.cx.reaches_lock_set(t) || self.never_lock_set(t))
            }
            hir::TyKind::Adt(..) if self.cx.is_class(ty) => {
                self.cx.counted(ty) && !self.cx.lock_counted(ty)
            }
            hir::TyKind::Dyn(iface, _) => {
                let (hir, all) = (self.cx.hir, self.cx.impls_of(iface));
                let impls: Vec<(u32, velt_sema::hir::TyId)> = (all.iter().map(|&k| hir.imp(k)))
                    .map(|i| (i.generics, i.ty))
                    .collect();
                !impls.is_empty()
                    && impls
                        .into_iter()
                        .all(|(g, t)| g == 0 && self.cx.is_class(t) && !self.cx.lock_counted(t))
            }
            _ => false,
        }
    }
}

fn scan(hir: Whole<'_>, def: DefId) -> Option<Scan<'_>> {
    let hir::Def::Fn(f) = hir.def(def) else {
        return None;
    };
    let captured: FxHashSet<LocalId> = f.captures.iter().map(|c| c.inner).collect();
    let outer_of = f.captures.iter().map(|c| (c.inner, c.outer)).collect();
    let mut s = Scan {
        hir,
        captured,
        outer_of,
        taken: vec![],
        lets: vec![],
        back: FxHashSet::default(),
        back_locals: FxHashSet::default(),
        fns: FxHashMap::default(),
        assigned: FxHashSet::default(),
        kept: vec![],
    };
    s.block(&f.body.block);
    Some(s)
}

struct Scan<'h> {
    hir: Whole<'h>,
    captured: FxHashSet<LocalId>,
    /// The body's captures: its variable → the one of the function making it.
    outer_of: FxHashMap<LocalId, LocalId>,
    /// Where an element is taken out of a captured container (the call's span).
    taken: Vec<velt_common::Span>,
    /// Variables bound to what such a call took (variable, the call's span).
    lets: Vec<(LocalId, velt_common::Span)>,
    /// Takes given straight back to a captured container, and variables given to one.
    back: FxHashSet<velt_common::Span>,
    back_locals: FxHashSet<LocalId>,
    /// Variables bound to a closure the body made.
    fns: FxHashMap<LocalId, Vec<DefId>>,
    /// Variables the body assigns after their `let` (`take = …`).
    assigned: FxHashSet<LocalId>,
    /// The closures the body keeps in a captured container.
    kept: Vec<DefId>,
}

impl Scan<'_> {
    /// Does kept closure `k`'s env hold more than known scalars: a capture of a closure the body
    /// made and never assigns again (`fns`), followed into its own captures, or of any type but
    /// a scalar's (`scalar`)?
    fn env_reaches(
        &self,
        k: DefId,
        scalar: &mut impl FnMut(Option<LocalId>, velt_sema::hir::TyId) -> bool,
        seen: &mut FxHashSet<DefId>,
    ) -> bool {
        if !seen.insert(k) {
            return false;
        }
        let hir::Def::Fn(f) = self.hir.def(k) else {
            return true;
        };
        for (i, c) in f.captures.iter().enumerate() {
            let made = self
                .fns
                .get(&c.outer)
                .filter(|_| !self.assigned.contains(&c.outer));
            if let Some(ds) = made {
                if ds.iter().any(|&d| self.env_reaches(d, scalar, seen)) {
                    return true;
                }
                continue;
            }
            match f.params.get(i) {
                Some(p) if scalar(self.outer_of.get(&c.outer).copied(), p.ty) => {}
                _ => return true,
            }
        }
        false
    }

    fn drops(&self) -> bool {
        self.taken.iter().any(|t| {
            !self.back.contains(t)
                && !(self.lets.iter()).any(|(l, at)| at == t && self.back_locals.contains(l))
        })
    }

    /// The closures `e` is: a closure, a variable bound to one this body made, or an array
    /// literal of them.
    fn fns_of(&self, e: &Expr, out: &mut Vec<DefId>) {
        match &strip(e).kind {
            E::Closure(d) => out.push(*d),
            E::Local(l, _) => out.extend(self.fns.get(l).into_iter().flatten()),
            E::ArrayLit(xs) => xs.iter().for_each(|x| self.fns_of(x, out)),
            _ => {}
        }
    }

    fn block(&mut self, b: &hir::Block) {
        for st in &b.stmts {
            match &st.kind {
                S::Let { local, init } => {
                    if let Some(init) = init {
                        if let Some(at) = self.take_of(init) {
                            self.lets.push((*local, at));
                        }
                        let mut fs = vec![];
                        self.fns_of(init, &mut fs);
                        if !fs.is_empty() {
                            self.fns.insert(*local, fs);
                        }
                        self.expr(init);
                    }
                }
                S::LetPat { init, .. } => self.expr(init),
                S::Expr(init) | S::Return(Some(init)) => self.expr(init),
                S::Return(None) | S::Break(_) | S::Continue(_) => {}
                S::If { cond, then, els } => {
                    self.expr(cond);
                    self.block(then);
                    if let Some(e) = els {
                        self.block(e);
                    }
                }
                S::While {
                    cond, body, step, ..
                } => {
                    self.expr(cond);
                    self.block(body);
                    if let Some(e) = step {
                        self.expr(e);
                    }
                }
                S::ForOf { iter, body, .. } => {
                    self.expr(iter);
                    self.block(body);
                }
                S::Try {
                    body,
                    catch,
                    finally,
                } => {
                    self.block(body);
                    if let Some((_, c)) = catch {
                        self.block(c);
                    }
                    if let Some(f) = finally {
                        self.block(f);
                    }
                }
                S::Block(b) => self.block(b),
            }
        }
        if let Some(v) = &b.value {
            self.expr(v);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Block(b) = &e.kind {
            return self.block(b);
        }
        if let E::Call { args, .. } = &e.kind {
            if self.removes(e) {
                self.taken.push(e.span);
            }
            // A change of a captured container given what was taken (`out.unshift(e)`).
            if args.first().is_some_and(|a| self.captured_root(a)) {
                for a in &args[1..] {
                    self.given_back(a);
                    let mut fs = vec![];
                    self.fns_of(a, &mut fs);
                    self.kept.extend(fs);
                }
            }
        }
        if let E::Assign { place, value } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.assigned.insert(l);
            }
            if self.captured_root(place) {
                let mut fs = vec![];
                self.fns_of(value, &mut fs);
                self.kept.extend(fs);
            }
        }
        super::frame_envs::children(e, &mut |x| self.expr(x));
    }

    /// Note what argument `a` of a call changing a captured container gives it back.
    fn given_back(&mut self, a: &Expr) {
        if let Some(at) = self.take_of(a) {
            self.back.insert(at);
        }
        match &strip(a).kind {
            E::Local(l, _) => {
                self.back_locals.insert(*l);
            }
            E::ArrayLit(xs) => xs.iter().for_each(|x| self.given_back(x)),
            _ => {}
        }
    }

    /// The span of the take `e` is (through `!`, a share or an upcast), if it is one.
    fn take_of(&self, e: &Expr) -> Option<velt_common::Span> {
        let x = strip(e);
        self.removes(x).then_some(x.span)
    }

    /// Is `e` a call taking an element out of a captured container?
    fn removes(&self, e: &Expr) -> bool {
        let E::Call { callee, args } = &e.kind else {
            return false;
        };
        let takes = match callee {
            Callee::Intrinsic(
                Intrinsic::ArrayPop | Intrinsic::ArrayRemove | Intrinsic::ArrayTake,
            ) => true,
            Callee::Def(d, _) => matches!(self.hir.def(*d), hir::Def::Fn(f)
                if [".shift", ".splice", ".pop", velt_common::std_key!(array_cut)]
                    .iter()
                    .any(|m| f.name.ends_with(m))),
            _ => false,
        };
        takes && args.first().is_some_and(|a| self.captured_root(a))
    }

    /// Is `e` a captured variable, or a part of one?
    fn captured_root(&self, e: &Expr) -> bool {
        let mut x = e;
        loop {
            match &x.kind {
                E::Local(l, _) => return self.captured.contains(l),
                E::Field { base, .. } | E::Index { base, .. } | E::UnwrapSome(base, _) => x = base,
                _ => return false,
            }
        }
    }
}

/// `e` through `!` (an unwrap, or a `match` on the value), a share and an upcast.
pub(super) fn strip(mut e: &Expr) -> &Expr {
    loop {
        e = match &e.kind {
            E::UnwrapSome(x, _) | E::Upcast(x) => x,
            E::Match { scrutinee, .. } => scrutinee,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => return e,
        };
    }
}
