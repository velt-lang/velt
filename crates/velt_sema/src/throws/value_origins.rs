//! Where the errors that come with a value come from (#5671).
//!
//! A promise (or a function) stored where a type written without errors is expected gives that
//! place its errors (`fn_types`, `promise_sites`). Its type says them only from the next check on,
//! once the places it was read from have them: with the types alone an error moves one store per
//! check (`p = Promise.reject(err)`, `{ key, p }`, `await entry.p`, …), and each step is a check
//! of the whole program. So a store also says where the value's errors come from, and the
//! inference of one check carries them through all of the steps ([`Ctx::seed_value_stores`]).
//! Nothing is added that the types would not have in the end: what isn't followed here is found
//! by its type, as before.

use rustc_hash::FxHashSet;

use velt_common::Span;
use velt_syntax::ast;

use super::fn_types::call_site;
use crate::body::expr::promise_then::is_promise_callback_fn;
use crate::body::stmt_shapes::closure_def;
use crate::body::{FnCx, LocalKind};
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{Callee, DefId, Expr, ExprKind as H, Intrinsic, LocalId, StmtKind, TyId, TyKind};

/// Where the errors of a promise (what it rejects with) or a function (what its calls throw)
/// come from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Origins {
    /// The sites holding them.
    pub(super) sites: Vec<Span>,
    /// What is known to throw them.
    pub(super) srcs: Vec<ThrowSrc>,
}

/// A value stored into a site: what is known to throw the errors that come with it, and the site.
#[derive(Clone)]
pub(crate) struct ValueStore {
    srcs: Vec<ThrowSrc>,
    to: Span,
    /// An async function's call stored as it is: all of its errors go there. Else only those the
    /// site doesn't allow yet, as where they are found by the value's type.
    call: bool,
}

/// How many values a value's errors are followed through.
const DEPTH: u32 = 16;

/// How many things known to throw a value's errors are kept, at most: one with more (a promise that
/// went through hundreds of `catch`es of one function) is found by its type.
const MOST: usize = 256;

/// The prelude's function that `Promise.reject(e)` calls.
const REJECT: &str = "promiseReject";

impl FnCx<'_, '_> {
    /// Where the errors that come with `h` come from, as far as that is known.
    pub(super) fn value_origins(&self, h: &Expr) -> Origins {
        let mut out = Origins::default();
        if self.cx.scopes[self.module].is_std {
            return out;
        }
        self.origins_into(h, &mut out, 0);
        out.once();
        out
    }

    /// [`Self::value_origins`] of `h` in a check with error-set variables, which carry the errors
    /// themselves, and hand the next check what it starts from: only an async function's call,
    /// whose promise has no variable.
    fn async_call_srcs(&self, h: &Expr) -> Vec<ThrowSrc> {
        let mut x = h;
        while let H::Upcast(y) | H::Cast(y) = &x.kind {
            x = y;
        }
        match &x.kind {
            H::Call {
                callee: Callee::Def(d, targs),
                ..
            } if self.is_async_fn(*d) => vec![ThrowSrc::Call(*d, targs.clone(), h.span)],
            _ => vec![],
        }
    }

    fn origins_into(&self, h: &Expr, out: &mut Origins, depth: u32) {
        if depth > DEPTH {
            return;
        }
        let depth = depth + 1;
        if matches!(self.cx.ty.kind(h.ty), TyKind::FnPtr { .. }) {
            if let Some(s) = self.cx.fn_sites.cast_sites.get(&h.span) {
                out.sites.push(*s);
                return;
            }
        }
        match &h.kind {
            H::Upcast(x) | H::Cast(x) | H::WrapSome(x) | H::UnwrapSome(x, _) => {
                self.origins_into(x, out, depth)
            }
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => self.origins_into(&args[0], out, depth),
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::PromiseWiden),
                args,
            } if args.len() == 1 => self.origins_into(&args[0], out, depth),
            H::UnwrapVariant { expr, .. } => self.part_origins(expr, h.ty, out, depth),
            // `p!`, `a ?? b`: the value matched, or what the arms give.
            H::Match { scrutinee, arms } => {
                self.part_origins(scrutinee, h.ty, out, depth);
                for a in arms {
                    self.origins_into(&a.body, out, depth);
                }
            }
            H::Block(b) => {
                let Some(v) = b.value.as_deref() else {
                    return;
                };
                let temp = match &v.kind {
                    H::Local(l, _) => b.stmts.iter().find_map(|s| match &s.kind {
                        StmtKind::Let { local, init } if local == l => init.as_ref(),
                        _ => None,
                    }),
                    _ => None,
                };
                self.origins_into(temp.unwrap_or(v), out, depth);
            }
            H::If { then, els, .. } => {
                self.origins_into(then, out, depth);
                self.origins_into(els, out, depth);
            }
            H::Local(l, _) => match self.local_place(*l, h.ty) {
                Some(s) => out.sites.push(s),
                None => out.extend(self.initial_origins(*l, h.ty)),
            },
            H::Call {
                callee: Callee::Def(d, targs),
                args,
            } if self.is_async_fn(*d) => match self.promise_maker(*d) {
                Some(name) => self.promise_origins(name, args, out, depth),
                None => out.srcs.push(ThrowSrc::Call(*d, targs.clone(), h.span)),
            },
            H::Call {
                callee: Callee::Def(d, _),
                args,
            } if self.promise_maker(*d).is_some_and(|n| n == REJECT) => {
                self.reason_origins(args, out);
            }
            // The promise of a call through a function value rejects with what is stored into
            // the function type, and into the `Promise<T>` written as its result.
            H::Call {
                callee: Callee::Indirect(f),
                ..
            } if matches!(self.cx.ty.kind(h.ty), TyKind::Promise(..)) => {
                if let Some(d) = self.called_closure(f) {
                    if self.is_async_fn(d) {
                        out.srcs.push(ThrowSrc::Call(d, vec![], h.span));
                        return;
                    }
                    let sites = &self.cx.fn_sites;
                    if let Some(at) = sites.closure_rets.get(&d) {
                        out.sites.extend(self.cx.stored_site(*at, h.ty));
                    }
                    let returned = sites.closure_returns.get(&self.cx.fn_info(d).span);
                    for (o, _) in returned.into_iter().flatten() {
                        out.extend(o.clone());
                    }
                }
                let mut of = Origins::default();
                self.origins_into(f, &mut of, depth);
                for s in of.sites {
                    out.sites.extend(self.cx.promise_site_in(s, h.ty));
                    out.sites.push(s);
                }
            }
            _ => out.sites.extend(self.site_of_value(h)),
        }
    }

    /// The origins of a part of type `ty` of `whole` (a member of a union, what an option holds).
    fn part_origins(&self, whole: &Expr, ty: TyId, out: &mut Origins, depth: u32) {
        let t = self.cx.ty.core(whole.ty).unwrap_or(whole.ty);
        if t == self.cx.ty.core(ty).unwrap_or(ty) {
            return self.origins_into(whole, out, depth);
        }
        if let H::Local(l, _) = &whole.kind {
            out.sites.extend(self.local_place(*l, ty));
        }
    }

    /// The closure that `f` is, a `const` holding one or a function declared in a body.
    fn called_closure(&self, f: &Expr) -> Option<DefId> {
        let H::Local(l, _) = &f.kind else {
            return None;
        };
        let known = self.f.closure_consts.get(l).copied();
        known.or_else(|| {
            let (f, l) = self.local_frame(*l)?;
            f.closure_consts.get(&l).copied()
        })
    }

    /// The name of the prelude function `d`, when it makes a promise from another one or from a
    /// reason (`then`, `Promise.reject`).
    fn promise_maker(&self, d: DefId) -> Option<&str> {
        let f = self.cx.try_fn(d)?;
        let name = f.name.rsplit("::").next().unwrap_or(&f.name);
        let known = name == REJECT || is_promise_callback_fn(name);
        (known && self.cx.scopes[f.module].is_std).then_some(name)
    }

    /// What the promise of a call of the prelude's `name` rejects with: for `then(f)` and
    /// `finally(f)`, the errors of the promise and the callback's; for `then(f, g)` and
    /// `catch(g)`, which handle the promise's, the callbacks' alone.
    fn promise_origins(&self, name: &str, args: &[Expr], out: &mut Origins, depth: u32) {
        if name == REJECT {
            return self.reason_origins(args, out);
        }
        let [p, callbacks @ ..] = args else {
            return;
        };
        let handled = name.starts_with("promiseThenElse")
            || name.starts_with("promiseCatch")
            || name.starts_with("promiseVoidCatch");
        if !handled {
            self.origins_into(p, out, depth);
        }
        for f in callbacks {
            if let Some(d) = closure_def(f).or_else(|| self.called_closure(f)) {
                out.srcs.push(ThrowSrc::Call(d, vec![], f.span));
            }
        }
    }

    /// `Promise.reject(e)` of a `catch` variable `e`: what its `try` throws.
    fn reason_origins(&self, args: &[Expr], out: &mut Origins) {
        let [e] = args else {
            return;
        };
        let mut e = e;
        while let H::Upcast(x) | H::Cast(x) = &e.kind {
            e = x;
        }
        if let H::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } = &e.kind
        {
            e = args.first().unwrap_or(e);
        }
        let H::Local(l, _) = &e.kind else {
            return;
        };
        let Some((f, l)) = self.local_frame(*l) else {
            return;
        };
        // Narrowed (`e instanceof MyError`), it is not all of them.
        if f.locals[l.0 as usize].ty != e.ty {
            return;
        }
        if let Some((_, srcs, _)) = f.caught.iter().find(|(c, ..)| *c == l) {
            out.srcs.extend(srcs.iter().cloned());
        }
    }

    /// Where the errors that local `l`'s values of type `t` come with are held: the site its type
    /// is written at; for a closure's parameter typed by its context, where the context's type is
    /// written; the name of a `let` without a type ([`Self::note_let_store`]).
    fn local_place(&self, l: LocalId, t: TyId) -> Option<Span> {
        let (f, l) = self.local_frame(l)?;
        let def = f.locals.get(l.0 as usize)?;
        if let Some(s) = self.cx.decl_site(def.span, def.ty) {
            return Some(s);
        }
        let sites = &self.cx.fn_sites;
        if sites.let_sets.contains_key(&def.span) {
            return Some(def.span);
        }
        let at = (sites.written.get(&def.span)).or_else(|| sites.context_params.get(&def.span))?;
        self.cx.stored_site(*at, t)
    }

    /// The origins of the value a `const` without a type was declared with ([`Self::note_origins`]).
    fn initial_origins(&self, l: LocalId, ty: TyId) -> Origins {
        let found = (self.local_frame(l)).and_then(|(f, l)| {
            let known = f.origins.iter().find(|(c, _)| *c == l)?;
            (f.locals.get(l.0 as usize)?.ty == ty).then(|| known.1.clone())
        });
        found.unwrap_or_default()
    }

    /// `const l = h`, without a type: what is stored from `l` has `h`'s origins.
    pub(crate) fn note_origins(&mut self, l: LocalId, h: &Expr) {
        let t = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        if self.cx.fn_sites.user_vars || !self.cx.takes_errors(t) {
            return;
        }
        let o = self.value_origins(h);
        if !o.sites.is_empty() || !o.srcs.is_empty() {
            self.f.origins.push((l, o));
        }
    }

    /// The closure about to be checked is stored at the current target: where the types its
    /// parameters `params` have from there are written.
    pub(crate) fn note_context_params(&mut self, exp: Option<TyId>, params: &[ast::ArrowParam]) {
        if self.cx.fn_sites.user_vars || params.iter().all(|p| p.ty.is_some()) {
            return;
        }
        let Some(site) = exp.and_then(|t| self.cx.target_site(t)) else {
            return;
        };
        let sites = &mut self.cx.fn_sites;
        let Some(written) = sites.param_types.get(&site) else {
            return;
        };
        for (p, at) in params.iter().zip(written) {
            if p.ty.is_none() {
                sites.context_params.insert(p.name.span, *at);
            }
        }
    }

    /// `h` is stored into site `to`: the errors that come with it go there.
    pub(crate) fn note_value_store(&mut self, h: &Expr, to: Span) {
        let srcs = self.async_call_srcs(h);
        let call = !srcs.is_empty();
        if call {
            (self.cx.fn_sites.value_stores).push(ValueStore { srcs, to, call });
        }
        if call || self.cx.fn_sites.user_vars {
            return;
        }
        let t = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let Some(t) = self.cx.promise_part(t).or(Some(t)) else {
            return;
        };
        if !self.cx.takes_errors(t) {
            return;
        }
        if let Some(d) = closure_def(h) {
            let at = self.cx.fn_info(d).span;
            let returned = self.cx.fn_sites.closure_returns.get(&at).cloned();
            for (o, p) in returned.unwrap_or_default() {
                let into =
                    (self.cx.promise_site_in(to, p)).or_else(|| self.cx.only_promise_site(to, p));
                if let Some(into) = into {
                    self.store_origins(o, p, into);
                }
            }
        }
        let o = self.value_origins(h);
        if o.sites.is_empty() && o.srcs.is_empty() {
            return;
        }
        let to = (self.cx.stored_site(to, t)).or_else(|| self.cx.only_promise_site(to, t));
        if let Some(to) = to {
            self.store_origins(o, t, to);
        }
    }

    /// `h` is returned by the closure at `closure`, which writes no result type: the errors that
    /// come with it go where the closure is stored ([`Self::note_value_store`]).
    pub(crate) fn note_closure_return(&mut self, closure: Span, h: &Expr) {
        let vars = self.cx.fn_sites.user_vars;
        let t = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let Some(t) = self.cx.promise_part(t).filter(|_| !vars) else {
            return;
        };
        let o = self.value_origins(h);
        if !o.sites.is_empty() || !o.srcs.is_empty() {
            let returned = &mut self.cx.fn_sites.closure_returns;
            returned.entry(closure).or_default().push((o, t));
        }
    }

    fn store_origins(&mut self, o: Origins, t: TyId, to: Span) {
        for s in o.sites {
            self.cx.value_flow(t, s, to);
        }
        if !o.srcs.is_empty() {
            self.cx.fn_sites.value_stores.push(ValueStore {
                srcs: o.srcs,
                to,
                call: false,
            });
        }
    }

    /// `h` is stored into local `l`, a `let` declared without a type that is no site: the errors
    /// that come with its values are held under its name (`FnSites::let_sets`).
    pub(crate) fn note_let_store(&mut self, l: LocalId, h: &Expr) {
        let t = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let vars = self.cx.fn_sites.user_vars;
        if vars || self.cx.scopes[self.module].is_std || !self.cx.takes_errors(t) {
            return;
        }
        let Some((f, l)) = self.local_frame(l) else {
            return;
        };
        let (name, declared) = match f.locals.get(l.0 as usize) {
            Some(d) if f.kinds.get(l.0 as usize) == Some(&LocalKind::Let) => (d.span, d.ty),
            _ => return,
        };
        let written = self.cx.fn_sites.written.get(&name).is_some();
        if written || self.cx.decl_site(name, declared).is_some() {
            return;
        }
        let o = self.value_origins(h);
        self.cx.fn_sites.let_sets.entry(name).or_default();
        self.store_origins(o, t, name);
    }

    /// `f`, a function value returning a promise, is called at `span`: besides what the promise
    /// rejects with, the call itself throws what is stored into the call's sites.
    pub(crate) fn promise_call_throws(&mut self, f: &Expr, span: Span) {
        let TyKind::FnPtr { ret, throws, .. } = *self.cx.ty.kind(f.ty) else {
            return;
        };
        // An `any` or `unknown` its type says it throws already is all of them.
        let all = self.cx.dynamic(throws).is_some();
        if all || self.cx.fn_sites.user_vars || !matches!(self.cx.ty.kind(ret), TyKind::Promise(..))
        {
            return;
        }
        for s in self.value_origins(f).sites {
            if self.cx.has_call_site(s) {
                self.throw_src(ThrowSrc::Indirect(ret, Some(call_site(s)), span));
            }
        }
    }

    /// `h`, a promise, is awaited: it throws what is stored where it comes from.
    pub(crate) fn await_origins(&mut self, h: &Expr) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        // One whose type rejects with an `any` or `unknown` throws nothing beyond that.
        let all = (self.cx.ty.promise_error(h.ty)).is_some_and(|e| self.cx.dynamic(e).is_some());
        let o = match all || self.cx.fn_sites.user_vars {
            true => Origins {
                sites: self.site_of_value(h).into_iter().collect(),
                srcs: vec![],
            },
            false => self.value_origins(h),
        };
        for s in o.sites {
            self.throw_src(ThrowSrc::Indirect(h.ty, Some(s), h.span));
        }
        for s in o.srcs {
            self.throw_src(s);
        }
    }

    /// The frame that declares local `l` (through the captures of the enclosing closures), and
    /// `l` there.
    pub(super) fn local_frame(&self, l: LocalId) -> Option<(&crate::body::Frame, LocalId)> {
        let mut frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        let mut f = frames.next()?;
        let mut l = l;
        for _ in 0..64 {
            if f.kinds.get(l.0 as usize) != Some(&LocalKind::Capture) {
                return Some((f, l));
            }
            l = f.captures.iter().find(|c| c.inner == l)?.outer;
            f = frames.next()?;
        }
        None
    }
}

impl super::fn_types::FnSites {
    /// Closure `def` at `at` is checked (again): what an earlier check of it returned is gone, and
    /// where that one wrote its result type.
    pub(crate) fn forget_closure_returns(&mut self, def: DefId, at: Span) {
        self.closure_returns.remove(&at);
        self.closure_rets.remove(&def);
    }

    /// The bodies whose places `inside` tells are checked again as new ones: what is known by the
    /// places of their parameters, assertions and variables is gone.
    pub(crate) fn forget_places(&mut self, inside: impl Fn(&Span) -> bool) {
        self.context_params.retain(|s, _| !inside(s));
        self.cast_sites.retain(|s, _| !inside(s));
        self.let_sets.retain(|s, _| !inside(s));
        self.closure_returns.retain(|s, _| !inside(s));
    }
}

impl Origins {
    /// Each origin once: `c ? p : p` has `p`'s twice, and a chain of those would double them at
    /// each step.
    fn once(&mut self) {
        let mut seen = FxHashSet::default();
        self.sites.retain(|s| seen.insert(*s));
        let mut seen = FxHashSet::default();
        self.srcs.retain(|s| {
            let of = match s {
                ThrowSrc::Direct(t, _) => (0, t.0, None),
                ThrowSrc::Call(d, ..) => (1, d.0, None),
                ThrowSrc::Slot { iface, .. } => (2, iface.0, None),
                ThrowSrc::Defaults(d, ..) => (3, d.0, None),
                ThrowSrc::Indirect(t, site, _) => (4, t.0, *site),
                ThrowSrc::AnyCall(_) => (5, 0, None),
            };
            seen.insert((of, s.span()))
        });
        if self.srcs.len() > MOST {
            self.srcs.clear();
        }
    }

    fn extend(&mut self, other: Origins) {
        self.sites.extend(other.sites);
        self.srcs.extend(other.srcs);
    }
}

impl Ctx<'_> {
    /// The closure's parameter named at `name` has its type from the one declared at `from`.
    pub(crate) fn note_context_param(&mut self, name: Span, from: Span) {
        if let Some(at) = self.written_range(from) {
            self.fn_sites.context_params.insert(name, at);
        }
    }

    /// The function value at `value` is asserted to a type whose site is `site`.
    pub(crate) fn note_cast_site(&mut self, value: Span, site: Span) {
        self.fn_sites.cast_sites.insert(value, site);
    }

    /// Is `t` a type whose values' errors are followed: a promise, or a function returning one?
    /// (What another function throws, its calls and the closures stored there bring already.)
    fn takes_errors(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Promise(..) => true,
            TyKind::FnPtr { ret, .. } => matches!(self.ty.kind(*ret), TyKind::Promise(..)),
            _ => false,
        }
    }

    /// The site at `range`, or written within it, that a value of type `t` stored there goes to.
    fn stored_site(&self, range: Span, t: TyId) -> Option<Span> {
        let t = self.ty.core(t).unwrap_or(t);
        let ids = self.fn_sites.by_file.get(&range.file)?;
        let here = |s: &Span| s.lo >= range.lo && s.hi <= range.hi;
        let found = (ids.iter().map(|&i| self.fn_sites.sites[i]))
            .filter(|(s, g)| here(s) && self.site_matches(*g, t, 0))
            .map(|(s, _)| s)
            .max_by_key(|s| s.hi - s.lo);
        found.or_else(|| {
            let body = *self.fn_sites.alias_written.get(&range)?;
            (body != range).then(|| self.stored_site(body, t)).flatten()
        })
    }

    /// Values of type `t` read from site `from` are stored into site `to`: what `from` holds goes
    /// to `to`, and for functions returning promises, what their calls throw goes to the call's
    /// site, and what the promises reject with to the `Promise<T>` written there too.
    fn value_flow(&mut self, t: TyId, from: Span, to: Span) {
        let returned = match *self.ty.kind(t) {
            TyKind::FnPtr { ret, .. } if matches!(self.ty.kind(ret), TyKind::Promise(..)) => ret,
            _ => return self.held_flow(from, to),
        };
        if self.has_call_site(from) && self.has_call_site(to) {
            self.held_flow(call_site(from), call_site(to));
        }
        let into = self.promise_site_in(to, returned).unwrap_or(to);
        if let Some(of) = self.promise_site_in(from, returned) {
            self.held_flow(of, into);
        }
        match self.fn_sites.let_sets.contains_key(&from) {
            true => self.held_flow(from, into),
            false => self.held_flow(from, to),
        }
    }

    /// What place `from` holds is stored into site `to`.
    fn held_flow(&mut self, from: Span, to: Span) {
        if from != to {
            let held = ThrowSrc::Indirect(self.ty.never, Some(from), to);
            self.fn_sites.value_stores.push(ValueStore {
                srcs: vec![held],
                to,
                call: false,
            });
        }
    }

    /// Has the type of functions returning promises at place `s` a site of its own for what their
    /// calls throw? One written as a function type has (`Ctx::resolve_fn_type`), and a `let`; a
    /// method's type or a closure's throws nothing itself.
    fn has_call_site(&self, s: Span) -> bool {
        self.fn_sites.param_types.contains_key(&s) || self.fn_sites.let_sets.contains_key(&s)
    }

    /// The one `Promise<T>` written at `range`, when `t` is a promise: a value of another type is
    /// stored there converted (`Promise<Page>` as a `Promise<unknown>`).
    fn only_promise_site(&self, range: Span, t: TyId) -> Option<Span> {
        if !matches!(self.ty.kind(t), TyKind::Promise(..)) {
            return None;
        }
        let ids = self.fn_sites.by_file.get(&range.file)?;
        let mut all = (ids.iter().map(|&i| self.fn_sites.sites[i]))
            .filter(|(s, g)| {
                s.lo >= range.lo
                    && s.hi <= range.hi
                    && matches!(self.ty.kind(*g), TyKind::Promise(..))
            })
            .map(|(s, _)| s);
        let Some(one) = all.next() else {
            let body = *self.fn_sites.alias_written.get(&range)?;
            return (body != range)
                .then(|| self.only_promise_site(body, t))
                .flatten();
        };
        all.all(|s| s == one).then_some(one)
    }

    /// Adds what the origins of the values stored into sites are found to throw so far to those
    /// sites. True when a site's set grew.
    pub(super) fn seed_value_stores(&mut self) -> bool {
        if self.fn_sites.program_has_vars() || self.fn_sites.is_last() {
            return false;
        }
        self.bring_value_stores()
    }

    /// [`Self::seed_value_stores`] in any check. One with error-set variables does it once they
    /// are solved and their sets are written into the next check's (`Ctx::var_seeds`), which
    /// would find these errors itself only at its end, and take another check for them.
    pub(super) fn bring_value_stores(&mut self) -> bool {
        let first = self.fn_sites.added;
        let stores = std::mem::take(&mut self.fn_sites.value_stores);
        // Again while one feeds another: a chain of them is written in the order it runs, mostly.
        loop {
            let before = self.fn_sites.added;
            for s in &stores {
                self.bring_value_store(s);
            }
            if self.fn_sites.added == before {
                break;
            }
        }
        self.fn_sites.value_stores = stores;
        self.fn_sites.added > first
    }

    fn bring_value_store(&mut self, store: &ValueStore) {
        for s in &store.srcs {
            let Some(e) = super::infer::src_final(self, s) else {
                continue;
            };
            let e = self.solved_type(e);
            let mut members = self.error_members(e);
            if !store.call {
                let held = self.site_set(store.to);
                members.retain(|m| self.error_outside(held, Some(*m)).is_some());
            }
            let ported: Option<Vec<_>> = members.into_iter().map(|m| self.port_thrown(m)).collect();
            if let Some(ported) = ported {
                self.add_to_site(store.to, &ported);
            }
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Origins {
        sites, srcs,
    }
    ValueStore {
        srcs, to, call,
    }
}
