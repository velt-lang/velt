//! Which closures a `read` callback makes run as its own code (`Work::ReadOwn`, closure.rs
//! `inner`): only those that take an element out of a container they captured (`out.shift()`,
//! `out.pop()`, `out.splice(…)`) and drop it there (`n += out.shift()!.length`), which the
//! `Work::Checked` code a closure otherwise gets leaves counted in read mode (#3126). One that
//! puts what it took back (`const e = out.pop()!; out.unshift(e)`), or takes nothing out, keeps
//! the `Checked` code, which runs it right (and without read mode's deferred frees each read).
//! One that keeps a closure in a container it captured (`fs.push(() => take())`) runs as the
//! callback's own code too: read mode hands that closure's env, and the caller's objects in it,
//! over once, however many closures share it.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId, StmtKind as S};

/// Does closure `def` run as the `read` callback's own code: it takes an element out of a
/// container it captured and drops it, or it keeps a closure in one (`fs.push(() => take())`,
/// `o.f = take`), whose env read mode hands over once however many closures share it
/// (glue/transfer_env.rs), where the `Checked` code would hand the caller's objects uncounted.
pub(super) fn runs_own(hir: &hir::Program, def: DefId) -> bool {
    scan(hir, def).is_some_and(|s| s.keeps || s.drops())
}

fn scan(hir: &hir::Program, def: DefId) -> Option<Scan<'_>> {
    let hir::Def::Fn(f) = hir.def(def) else {
        return None;
    };
    let captured: FxHashSet<LocalId> = f.captures.iter().map(|c| c.inner).collect();
    let mut s = Scan {
        hir,
        captured,
        taken: vec![],
        lets: vec![],
        back: FxHashSet::default(),
        back_locals: FxHashSet::default(),
        fns: FxHashSet::default(),
        keeps: false,
    };
    s.block(&f.body.block);
    Some(s)
}

struct Scan<'h> {
    hir: &'h hir::Program,
    captured: FxHashSet<LocalId>,
    /// Where an element is taken out of a captured container (the call's span).
    taken: Vec<velt_common::Span>,
    /// Variables bound to what such a call took (variable, the call's span).
    lets: Vec<(LocalId, velt_common::Span)>,
    /// Takes given straight back to a captured container, and variables given to one.
    back: FxHashSet<velt_common::Span>,
    back_locals: FxHashSet<LocalId>,
    /// Variables bound to a closure the body made.
    fns: FxHashSet<LocalId>,
    /// Whether the body keeps a closure in a captured container.
    keeps: bool,
}

impl Scan<'_> {
    fn drops(&self) -> bool {
        self.taken.iter().any(|t| {
            !self.back.contains(t)
                && !(self.lets.iter()).any(|(l, at)| at == t && self.back_locals.contains(l))
        })
    }

    /// Is `e` a closure, a variable bound to one this body made, or an array literal of one?
    fn is_fn(&self, e: &Expr) -> bool {
        match &strip(e).kind {
            E::Closure(_) => true,
            E::Local(l, _) => self.fns.contains(l),
            E::ArrayLit(xs) => xs.iter().any(|x| self.is_fn(x)),
            _ => false,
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
                        if self.is_fn(init) {
                            self.fns.insert(*local);
                        }
                        self.expr(init);
                    }
                }
                S::LetPat { init, .. } | S::Expr(init) | S::Return(Some(init)) => self.expr(init),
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
                    self.keeps |= self.is_fn(a);
                }
            }
        }
        if let E::Assign { place, value } = &e.kind {
            self.keeps |= self.captured_root(place) && self.is_fn(value);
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
            Callee::Intrinsic(Intrinsic::ArrayPop | Intrinsic::ArrayRemove) => true,
            Callee::Def(d, _) => matches!(self.hir.def(*d), hir::Def::Fn(f)
                if [".shift", ".splice", ".pop"].iter().any(|m| f.name.ends_with(m))),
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
fn strip(mut e: &Expr) -> &Expr {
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
