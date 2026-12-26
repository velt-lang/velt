//! A promise a synchronous function returns from a call (`function get(k) { return load(k); }`
//! with `load` async): the function returns the call's promise unstarted, as the call itself does
//! (start.rs), and its caller starts it when it keeps the value, or awaits or spawns it from its
//! start. Before, the function started the promise (`schedStart`) and an `await get(k)` then
//! waited for a started node instead of polling the promise in its own state.
//!
//! The promise's first run moves from before the function returns to just after: sound only when
//! nothing observable runs in between. So a return point is left lazy only when:
//! - it is a `return <call>` among the body's statements, in an `if`'s branches or in a plain
//!   block, or the body's trailing value (no loop, no `try`/`finally` and no `using` around it:
//!   their exits run code);
//! - the call is of an async function, an async host function, a function value, a virtual or
//!   interface method returning a promise (their callers start such a promise), another function
//!   whose returns are lazy, or `Promise.all`, whose inputs run already (kept.rs);
//! - nothing the return drops can run a `dispose` (`drops_dispose`): no owned param or local of
//!   such a type, no argument of the call a temporary of one.
//!
//! The function is not `main` (its caller, `velt_main`, does not start a promise). Callers of a
//! function whose returns may be lazy start its promise when they keep it (`call_value`; starting
//! one started already does nothing), so every one of its returns may be either. Statements
//! before the return run before the call either way. A `spawn` is the caller that starts such a
//! promise on another task: only where nothing the call was given is this one's (hand.rs).

use velt_sema::hir::{self, DefId, PassMode, TyKind};

use crate::lower::Cx;

impl Cx<'_> {
    /// Whether some return of function `d` leaves its promise unstarted (module docs). Memoized:
    /// of functions that return each other's calls, all do where one does (cyclic.rs).
    pub(in crate::lower) fn returns_lazy(&mut self, d: DefId) -> bool {
        // What the definition alone rules out is no question of its own.
        let hir = self.hir;
        let may = matches!(hir.def(d), hir::Def::Fn(f)
            if !f.is_async && !f.is_generator && self.raw_promise(f.ret));
        may && crate::lower::record::answer("returns_lazy", d, |_| self.find_returns_lazy(d))
    }

    fn find_returns_lazy(&mut self, d: DefId) -> bool {
        let hir = self.hir;
        let hir::Def::Fn(f) = hir.def(d) else {
            return false;
        };
        if hir.is_entry(d) {
            return false;
        }
        if let Some(started) = self.started_returns.begin(d) {
            return !started;
        }
        let started = self.lazy_return_points(f).is_empty();
        !self.started_returns.end(started)
    }

    /// The return values of sync function `f` (declared by definition `d`) left unstarted:
    /// none unless [`Self::returns_lazy`] says so, so a caller asking that never misses one.
    pub(in crate::lower) fn lazy_returns_of(
        &mut self,
        d: DefId,
        f: &hir::FnDef,
    ) -> Vec<*const hir::Expr> {
        if !self.returns_lazy(d) {
            return vec![];
        }
        (self.lazy_return_points(f).into_iter())
            .map(|v| v as *const hir::Expr)
            .collect()
    }

    /// The return values of `f` that may stay lazy (module docs), when nothing it drops at a
    /// return can run a `dispose`.
    pub(super) fn lazy_return_points<'a>(&mut self, f: &'a hir::FnDef) -> Vec<&'a hir::Expr> {
        let params = f.params.len();
        for (i, l) in f.body.locals.iter().enumerate().skip(f.captures.len()) {
            let owned = i >= params || f.params[i].mode == PassMode::Owned;
            if owned && self.drops_dispose(l.ty) {
                return vec![];
            }
        }
        let mut out = vec![];
        self.lazy_points_in(&f.body.block, &mut out);
        if let Some(v) = &f.body.block.value {
            if self.lazy_value(v) {
                out.push(&**v);
            }
        }
        out
    }

    fn lazy_points_in<'a>(&mut self, b: &'a hir::Block, out: &mut Vec<&'a hir::Expr>) {
        for s in &b.stmts {
            match &s.kind {
                hir::StmtKind::Return(Some(v)) if self.lazy_value(v) => {
                    out.push(v);
                }
                hir::StmtKind::If { then, els, .. } => {
                    self.lazy_points_in(then, out);
                    if let Some(e) = els {
                        self.lazy_points_in(e, out);
                    }
                }
                hir::StmtKind::Block(inner) => self.lazy_points_in(inner, out),
                _ => {}
            }
        }
    }

    /// Whether returned value `v` is a call whose promise its callers start (module docs), with
    /// no temporary argument whose drop can run a `dispose`.
    fn lazy_value(&mut self, v: &hir::Expr) -> bool {
        let hir::ExprKind::Call { callee, args } = &v.kind else {
            return false;
        };
        if !self.raw_promise(v.ty) {
            return false;
        }
        let callee_ok = match callee {
            hir::Callee::Def(d, _) => {
                self.is_async_fn(*d) || self.is_async_host(*d) || self.returns_lazy(*d)
            }
            hir::Callee::Indirect(c) => !self.drops_temp(c),
            hir::Callee::Virtual { .. }
            | hir::Callee::Dyn { .. }
            | hir::Callee::ParamMethod { .. } => true,
            // The join takes the promises over: no temporary of them is dropped here.
            hir::Callee::Intrinsic(hir::Intrinsic::PromiseAll) => return true,
            _ => false,
        };
        callee_ok && !args.iter().any(|a| self.drops_temp(a))
    }

    /// Whether `e`, evaluated for a call, leaves a temporary whose drop can run a `dispose`.
    fn drops_temp(&mut self, e: &hir::Expr) -> bool {
        match &e.kind {
            hir::ExprKind::Local(..) | hir::ExprKind::Lit(_) => false,
            hir::ExprKind::Field { base, .. } => self.drops_temp(base),
            _ => self.drops_dispose(e.ty),
        }
    }

    /// Whether `t`, as declared, is a promise type.
    fn raw_promise(&self, t: hir::TyId) -> bool {
        let r = self.ph_rep(t);
        !self.is_ph(r) && matches!(self.raw_kind(r), TyKind::Promise(..))
    }
}

impl crate::lower::FnLower<'_, '_> {
    /// Before statement `s`, with `rest` left of its block: `const p = Promise.all(xs)` whose next
    /// statement awaits `p`, its last use (`await p`, `const l = await p`, `return await p`), is
    /// left unstarted, as in `await Promise.all(xs)`. Nothing runs in between and nobody else
    /// holds it, so only its cost tells the difference (kept.rs).
    pub(in crate::lower) fn note_awaited_join(
        &mut self,
        s: &hir::Stmt,
        rest: (&[hir::Stmt], Option<&hir::Expr>),
    ) {
        use hir::StmtKind as S;
        let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        else {
            return;
        };
        let join = matches!(
            &e.kind,
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::PromiseAll),
                ..
            }
        );
        let next = match rest {
            ([next, ..], _) => match &next.kind {
                S::Let { init: Some(e), .. } | S::Expr(e) | S::Return(Some(e)) => e,
                _ => return,
            },
            ([], Some(v)) => v,
            _ => return,
        };
        let hir::ExprKind::Await(p) = &next.kind else {
            return;
        };
        let last = matches!(p.kind, hir::ExprKind::Local(l, hir::UseMode::Move) if l == *local);
        if join && last && !self.info[local.0 as usize].cell {
            self.lazy_call = true;
        }
    }

    /// Whether returned value `v` is one of this function's lazy returns (module docs).
    pub(in crate::lower) fn lazy_return(&self, v: &hir::Expr) -> bool {
        self.lazy_returns.iter().any(|&p| std::ptr::eq(p, v))
    }
}
