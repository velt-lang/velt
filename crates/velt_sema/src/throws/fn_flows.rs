//! Which site a function value is stored into, and where the values of a site go
//! (`fn_types`, https://veltlang.com/docs/reference/errors/ "Dynamic calls").
//!
//! A closure created where a value of a site's type is stored (an argument for a parameter,
//! the initializer of a typed variable, a returned value, a field's value) throws into that
//! site only. A value read from one site and stored into another (an argument read from a
//! parameter) is a flow: what is stored into the first site is stored into the second. A
//! call through a value read from a site throws what is stored into that site. Where the
//! site is not known, the sites are matched by type, as before.

use velt_common::Span;
use velt_syntax::ast;

use super::fn_types::{is_call_site, Portable};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// How many closures this process has recorded as throwing into the site their expected
/// function type's variable names (`Ctx::note_closure_def`): for tests, as `check_rounds`.
static CLOSURE_DEFS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// [`CLOSURE_DEFS`]'s count so far.
pub fn closure_site_defs() -> usize {
    CLOSURE_DEFS.load(std::sync::atomic::Ordering::Relaxed)
}

impl Ctx<'_> {
    /// The structural matches of this check (`seed_fn_sites`) whose value reached no site
    /// through its variable: added to their sites.
    pub(crate) fn flush_structural(&mut self) {
        for (v, spans, members) in std::mem::take(&mut self.fn_sites.structural) {
            if self.fn_sites.var_values.contains(&v) {
                continue;
            }
            for s in spans {
                self.add_to_site(s, &members);
            }
        }
    }

    /// `from` and `to` are function types that differ only in what they throw: `Some(true)`
    /// when `to` allows every error of `from` (a value converts through a wrapper), else
    /// `Some(false)`, after adding `from`'s errors to the sites `to` may come from (a value of a
    /// function type stored into one written without `throws`).
    pub(crate) fn fn_throws_differ(&mut self, from: TyId, to: TyId) -> Option<bool> {
        let (
            TyKind::FnPtr {
                params: p,
                ret: r,
                throws: e,
                rest: pr,
            },
            TyKind::FnPtr {
                params: q,
                ret: s,
                throws: f,
                rest: qr,
            },
        ) = (self.ty.kind(from).clone(), self.ty.kind(to).clone())
        else {
            return None;
        };
        let promise_err = |cx: &mut Self, t: TyId| match cx.rejection_error(t) {
            Some(e) => {
                let never = cx.ty.never;
                match cx.ty.kind(t) {
                    TyKind::Promise(v, _) => (*v, Some(e)),
                    _ => (cx.with_rejection_error(t, never), Some(e)),
                }
            }
            None => (t, None),
        };
        let ((rv, re), (sv, se)) = (promise_err(self, r), promise_err(self, s));
        if p != q || pr != qr || rv != sv || re.is_some() != se.is_some() || (e == f && re == se) {
            return None;
        }
        let have = self.join_errors(Some(e), re);
        let want = self.join_errors(Some(f), se);
        if self.error_outside(want, have).is_none() {
            return Some(true);
        }
        // A function type returning a generator, written without `throws`: what the call throws
        // (a generator function's defaults) goes to its call's site, the generator's errors to
        // the type's own (#4470).
        let have = match self.seed_call_errors(from, to, e, se.is_some()) {
            true => re,
            false => have,
        };
        if let Some(have) = have {
            let site = self.target_site(to);
            // Stored into the site written for `to` (not one of the same shape, which a std
            // parameter such as a sort's comparator matches without taking the errors).
            let known = site.or_else(|| self.var_site(to)).is_some();
            if self.seed_fn_sites(to, have, site, Some(from)) && known {
                self.fn_sites.fn_value_seeded = Some(from);
            }
        }
        Some(false)
    }

    /// The site whose error-set variable is function type `t`'s error type, if it is one
    /// (`throws::vars`). Not the second site of a function type returning a generator, which
    /// takes only what a call throws ([`Ctx::call_var_site`]).
    pub(crate) fn var_site(&self, t: TyId) -> Option<Span> {
        self.any_var_site(t).filter(|s| !is_call_site(*s))
    }

    /// The second site of function type `t`, returning a generator, whose variable is its error
    /// type: what a call of a generator function stored into it throws (its defaults, #4470).
    pub(crate) fn call_var_site(&self, t: TyId) -> Option<Span> {
        self.any_var_site(t).filter(|s| is_call_site(*s))
    }

    fn any_var_site(&self, t: TyId) -> Option<Span> {
        let TyKind::FnPtr { throws, .. } = self.ty.kind(t) else {
            return None;
        };
        let n = self.err_var(*throws)?;
        self.fn_sites.vars.get(n as usize).copied()
    }

    /// The type of the parameter or field named at `name` is written at `ty`.
    pub(crate) fn note_written_type(&mut self, name: Span, ty: Span) {
        if name != Span::DUMMY && ty != Span::DUMMY {
            self.fn_sites.written.insert(name, ty);
        }
    }

    /// The site written within `range` (the outermost one) whose type is `t`'s function type,
    /// or its promise type (`promise_sites`).
    pub(crate) fn site_in(&self, range: Span, t: TyId) -> Option<Span> {
        let t = self.site_core(t);
        if !matches!(self.ty.kind(t), TyKind::FnPtr { .. }) && !self.takes_rejections(t) {
            return None;
        }
        let ids = self.fn_sites.by_file.get(&range.file)?;
        let mut best: Option<Span> = None;
        for &i in ids {
            let (s, g) = self.fn_sites.sites[i];
            if g != t || s.lo < range.lo || s.hi > range.hi {
                continue;
            }
            if best.is_none_or(|b| s.hi - s.lo > b.hi - b.lo) {
                best = Some(s);
            }
        }
        // A type alias written there: the sites are in its body, where a generic alias's are
        // written in terms of its parameters (`type Table<T> = Record<string, Promise<T>>`).
        match (best, self.fn_sites.alias_written.get(&range)) {
            (None, Some(&body)) if body != range => {
                (self.site_in(body, t)).or_else(|| self.promise_site_in(body, t))
            }
            _ => best,
        }
    }

    /// The site of the parameter, field or variable declared at `name` with type `t`.
    pub(crate) fn decl_site(&self, name: Span, t: TyId) -> Option<Span> {
        // A declaration's type is written in its own file, which must have sites.
        if !self.fn_sites.by_file.contains_key(&name.file) {
            return None;
        }
        match self.fn_sites.written.get(&name) {
            Some(&w) => self.site_in(w, t),
            // `let f = () => {}`: the site is the name (`untyped_let_site`).
            None => self.site_in(name, t),
        }
    }

    /// The site a value of type `to` being stored is stored into, if it is known.
    pub(crate) fn target_site(&self, to: TyId) -> Option<Span> {
        let s = self.fn_sites.target?;
        let to = self.site_core(to);
        let typed = (self.fn_sites.by_file.get(&s.file).into_iter().flatten())
            .any(|&i| self.fn_sites.sites[i] == (s, to));
        if typed {
            return Some(s);
        }
        // A `Promise<T>` written within the target's type: a generic parameter's, a tuple
        // element's, a union member (`promise_sites`).
        match self.takes_rejections(to) {
            true => self.promise_site_in(s, to),
            false => None,
        }
    }

    /// A closure created at `span` where a value of type `exp` is stored into the current
    /// target site: it throws into that site.
    pub(crate) fn note_closure_site(&mut self, span: Span, exp: Option<TyId>) {
        let Some(site) = exp.and_then(|t| self.target_site(t)) else {
            return;
        };
        self.fn_sites.closure_sites.insert(span, site);
    }

    /// The site closure `d` was created for.
    pub(crate) fn closure_site(&self, d: DefId) -> Option<Span> {
        if let Some(&s) = self.fn_sites.closure_defs.get(&d) {
            return Some(s);
        }
        let span = self.fn_info(d).span;
        self.fn_sites.closure_sites.get(&span).copied()
    }

    /// Closure `d` was checked against function type `exp`: when `exp`'s error type is a
    /// site's variable, `d` throws into that site (`closure_site`). Not an `async` closure,
    /// whose errors reject its promise, nor a generator, whose errors come out of `next()`:
    /// neither throws where it is called.
    pub(crate) fn note_closure_def(&mut self, d: DefId, exp: Option<TyId>) {
        let f = self.fn_info(d);
        if f.is_async || f.is_generator {
            return;
        }
        if let Some(s) = exp.and_then(|t| self.var_site(t)) {
            CLOSURE_DEFS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.fn_sites.closure_defs.insert(d, s);
            let span = self.fn_info(d).span;
            let known = self.fn_sites.found.closure_targets.entry(span).or_default();
            if !known.contains(&s) {
                known.push(s);
            }
        }
    }

    /// Closure `d` was made by a check that is undone, and another closure may be made in its
    /// definition: where `d` throws into and whether it ends in a rest parameter don't hold for
    /// that one (`body::recheck`).
    pub(crate) fn forget_closure_def(&mut self, d: DefId) {
        self.fn_sites.closure_defs.remove(&d);
        self.fn_sites.rest_closures.remove(&d);
    }

    /// The sites closure `d`, used as a value of function type `used_as`, throws into: the one
    /// its type's variable named in this check, else those an earlier check found for its span
    /// that `used_as` is a value of ([`Ctx::earlier_closure_sites`]), else the site it was
    /// stored into. None when no site is known.
    pub(crate) fn closure_sites_for(&mut self, d: DefId, used_as: TyId) -> Vec<Span> {
        if let Some(&s) = self.fn_sites.closure_defs.get(&d) {
            return vec![s];
        }
        let span = self.fn_info(d).span;
        let earlier = self.earlier_closure_sites(span, used_as);
        match earlier.is_empty() {
            true => self.closure_site(d).into_iter().collect(),
            false => earlier,
        }
    }

    /// Of the sites earlier checks found for the closures made at `span`
    /// (`FnTypeSeeds::closure_targets`), those whose type in this check is `used_as` itself,
    /// else the first one whose written type `used_as` is a value of. One closure stands for
    /// every site of its type: a conversion out of `any` makes one per function type
    /// (`dynamic_fn_views`), so the hooks of an interface written alike share it, and those
    /// whose sets differ already have types of their own (#3041). Without such a site, the
    /// first whose written type `used_as` is a value of, else the first that takes a closure of
    /// type `used_as` as TypeScript does ([`Ctx::site_accepts`]): a closure with an `any` or
    /// optional parameter, or a narrower result, passed where the site's type is expected
    /// (#3040).
    fn earlier_closure_sites(&mut self, span: Span, used_as: TyId) -> Vec<Span> {
        let Some(earlier) = self.fn_sites.seeds.closure_targets.get(&span).cloned() else {
            return vec![];
        };
        let typed: Vec<(Span, TyId)> = (earlier.iter())
            .flat_map(|&s| {
                (self.fn_sites.sites.iter())
                    .filter(move |&&(at, _)| at == s)
                    .copied()
            })
            .collect();
        let same: Vec<Span> = (earlier.iter().copied())
            .filter(|&s| typed.contains(&(s, used_as)))
            .collect();
        if !same.is_empty() {
            return same;
        }
        // Every one of them: sites written alike can't be told apart by type (a conversion's
        // adapters for a call signature and for a method's result, #4823).
        let value_of: Vec<Span> = (typed.iter())
            .filter(|&&(_, g)| {
                self.site_matches(g, used_as, 0) || self.instance_of_site(g, used_as)
            })
            .map(|&(s, _)| s)
            .collect();
        if !value_of.is_empty() {
            return value_of;
        }
        let taken = (typed.iter()).find(|&&(_, g)| self.site_accepts(g, used_as));
        taken.map(|&(s, _)| s).into_iter().collect()
    }

    /// Values read from site `from` are stored into site `to`.
    pub(crate) fn site_flow(&mut self, from: Span, to: Span) {
        if from == to {
            return;
        }
        let out = self.fn_sites.flows.entry(from).or_default();
        if out.contains(&to) {
            return;
        }
        out.push(to);
        let set = (self.fn_sites.found.sites.get(&from).cloned()).unwrap_or_default();
        if !set.is_empty() {
            self.add_to_site(to, &set);
        }
    }

    /// Add `members` to what site `s` throws, and to the sites its values flow to.
    /// A generic closure throwing `err` is stored into a generic function type written without
    /// `throws` at `spans` (`crate::generic_fns`), which does not allow it: add `err` to those
    /// sites, as [`Ctx::seed_fn_sites`] does for a function type. False when `err` can't be
    /// kept (then the use is reported).
    pub(crate) fn seed_generic_sites(&mut self, spans: &[Span], err: TyId) -> bool {
        // An error-set variable (a call of a function-typed parameter) is only solved after
        // the bodies: check again with the sets written in, where it is a set.
        if self.mentions_err_var(err) {
            if self.fn_sites.is_last() {
                return false;
            }
            self.fn_sites.fallback();
            return true;
        }
        let mut members = vec![];
        for m in self.error_members(err) {
            match self.port_thrown(m) {
                Some(p) => members.push(p),
                None => return false,
            }
        }
        if spans.is_empty() || self.fn_sites.is_last() {
            return false;
        }
        for &s in spans {
            self.add_to_site(s, &members);
        }
        true
    }

    /// What a function value of type `fn_ty` throws joins the site at `s` (and the sites it flows
    /// into): a value stored there by a write the type checker can't follow, a method written
    /// through `any` (`body/expr/dynamic_write.rs`, `crate::iface_method_writes`).
    pub(crate) fn add_thrown_to_site(&mut self, s: Span, fn_ty: TyId) {
        let TyKind::FnPtr { throws, .. } = *self.ty.kind(fn_ty) else {
            return;
        };
        if throws == self.ty.never || throws == self.ty.error {
            return;
        }
        if let Some(p) = self.port_thrown(throws) {
            self.add_to_site(s, &[p]);
        }
    }

    pub(super) fn add_to_site(&mut self, s: Span, members: &[Portable]) {
        let mut work = vec![s];
        while let Some(s) = work.pop() {
            let set = self.fn_sites.found.sites.entry(s).or_default();
            // A site many error types reach (one per class a program's traps throw) is tested
            // through a hash set: a `contains` per member made adding them quadratic.
            let new: Vec<Portable> = if set.len() * members.len() > 64 {
                let have: rustc_hash::FxHashSet<&Portable> = set.iter().collect();
                let mut seen = rustc_hash::FxHashSet::default();
                (members.iter())
                    .filter(|p| !have.contains(p) && seen.insert(*p))
                    .cloned()
                    .collect()
            } else {
                let mut new: Vec<Portable> = vec![];
                for p in members {
                    if !set.contains(p) && !new.contains(p) {
                        new.push(p.clone());
                    }
                }
                new
            };
            let grew = !new.is_empty();
            self.fn_sites.added += new.len();
            if grew {
                self.fn_sites.found.origins.added(s, &new);
            }
            set.extend(new);
            if grew {
                self.fn_sites.grew = true;
                self.fn_sites.sites_grew = true;
                self.fn_sites.indirect.clear();
                self.fn_sites.indirect_sites.clear();
                work.extend(self.fn_sites.flows.get(&s).into_iter().flatten().copied());
            }
        }
    }

    /// What the functions stored into site `s` throw, once the bodies are checked: what a field
    /// with its own `throws` clause must allow to store a written method
    /// (`crate::iface_method_writes`).
    pub(crate) fn site_errors(&mut self, s: Span) -> Option<TyId> {
        self.site_set(s)
    }

    /// What is stored into site `s`, as found so far.
    pub(super) fn site_set(&mut self, s: Span) -> Option<TyId> {
        if let Some(e) = self.fn_sites.indirect_sites.get(&s) {
            return *e;
        }
        let ps = (self.fn_sites.found.sites.get(&s).cloned()).unwrap_or_default();
        let ms: Vec<TyId> = ps.iter().filter_map(|p| self.unport(p)).collect();
        let e = self.error_union(&ms);
        self.fn_sites.indirect_sites.insert(s, e);
        e
    }
}

impl crate::body::FnCx<'_, '_> {
    /// The site the value of `h` is read from: a parameter, a variable or a field whose
    /// written type is a site.
    pub(crate) fn site_of_value(&self, h: &crate::hir::Expr) -> Option<Span> {
        use crate::hir::ExprKind as H;
        match &h.kind {
            H::Local(l, _) => self.local_site(*l),
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(crate::defs::DefInfo::Global(g)) => self.cx.decl_site(g.span, g.ty),
                _ => None,
            },
            H::Field { base, index, .. } => {
                let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
                    return None;
                };
                let f = self.cx.adt(*d)?.fields.get(*index as usize)?;
                let anon = self.cx.fn_sites.anon_written.get(&(*d, *index)).copied();
                (self.cx.decl_site(f.span, f.declared))
                    .or_else(|| self.cx.decl_site(f.span, h.ty))
                    .or_else(|| self.cx.site_in(anon?, h.ty))
            }
            // An element of an array, `Map` or `Record` of promises: the container's site.
            H::Index { base, .. } => self.site_of_value(base),
            H::Call {
                callee: crate::hir::Callee::Def(g, _),
                ..
            } => {
                let f = self.cx.fn_info(*g);
                self.cx.site_in(f.ret_span?, f.ret)
            }
            // A field read through an interface value: its getter slot follows the methods.
            H::Call {
                callee: crate::hir::Callee::Dyn { slot, .. },
                args,
            } => {
                let TyKind::Dyn(d, _) = self.cx.ty.kind(args.first()?.ty) else {
                    return None;
                };
                let info = self.cx.iface(*d)?;
                let f = info
                    .fields
                    .get((*slot as usize).checked_sub(info.methods.len())?)?;
                (self.cx.decl_site(f.span, f.declared)).or_else(|| self.cx.decl_site(f.span, h.ty))
            }
            _ => None,
        }
    }

    /// The site of the result type of the declared function whose body is being checked.
    pub(crate) fn return_site(&self, ret: TyId) -> Option<Span> {
        if self.cx.fn_sites.by_file.is_empty() {
            return None;
        }
        // A closure's or nested function's own written result.
        let rs = match self.outer.is_empty() {
            true => self.cx.fn_info(self.body_def?).ret_span?,
            false => self.f.return_site.ret_span?,
        };
        self.cx.site_in(rs, ret).or(Some(rs))
    }

    /// The site of local `l` (through the captures of the enclosing closures).
    fn local_site(&self, l: crate::hir::LocalId) -> Option<Span> {
        let mut frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        let mut f = frames.next()?;
        let mut l = l;
        for _ in 0..64 {
            let i = l.0 as usize;
            let def = f.locals.get(i)?;
            if f.kinds.get(i) != Some(&crate::body::LocalKind::Capture) {
                return self.cx.decl_site(def.span, def.ty);
            }
            l = f.captures.iter().find(|c| c.inner == l)?.outer;
            f = frames.next()?;
        }
        None
    }

    /// Store `h` (already checked) into site `to`: values read from its own site flow there.
    pub(crate) fn flow_into(&mut self, h: &crate::hir::Expr, to: Option<Span>) {
        if let Some(to) = to {
            let at = match &h.kind {
                crate::hir::ExprKind::Closure(c) => Some(self.cx.fn_info(*c).span),
                _ => None,
            };
            self.cx.bind_stored_fn(at, h.ty, to);
        }
        if let (Some(to), Some(from)) = (to, self.site_of_value(h)) {
            self.cx.site_flow(from, to);
            // An array, `Set` or `Map` of promises is shared: what is stored through either name
            // is in both (`promise_sites`).
            let t = self.cx.ty.core(h.ty).unwrap_or(h.ty);
            if self.cx.site_core(t) != t {
                self.cx.site_flow(to, from);
            }
        }
    }

    /// The value `check` checks, stored into `site`: the target of a closure created for it,
    /// and of the values read from another site.
    pub(crate) fn stored_into(
        &mut self,
        site: Option<Span>,
        check: impl FnOnce(&mut Self) -> crate::hir::Expr,
    ) -> crate::hir::Expr {
        let outer = self.set_target(site);
        let h = check(self);
        self.set_target(outer);
        self.flow_into(&h, site);
        h
    }

    /// Make `site` the target of the value checked next, returning the previous target.
    pub(crate) fn set_target(&mut self, site: Option<Span>) -> Option<Span> {
        std::mem::replace(&mut self.cx.fn_sites.target, site)
    }

    /// The site the argument at `arg` for parameter `p` is stored into: the parameter's, or
    /// for the value of a `push`, the site of its array's element type.
    pub(crate) fn arg_site(&mut self, p: &crate::defs::ParamSig, arg: Span) -> Option<Span> {
        let pushed = (self.cx.fn_sites.push).filter(|(a, _)| *a == arg);
        // An argument of a call through a function value read from a site: where the
        // parameter's type is written in that site's function type.
        let through = (self.cx.fn_sites.value_args.iter().rev())
            .find(|(a, _)| *a == arg)
            .map(|(_, s)| *s);
        let pushed = pushed.or(through.map(|s| (arg, s)));
        // The parameter's own site, else the receiver's (a parameter typed by its class's type
        // argument), else where the parameter's type is written.
        let exact = (self.cx.fn_sites.by_file.contains_key(&p.span.file))
            .then(|| self.cx.decl_site(p.span, p.ty))
            .flatten();
        let site = (exact.or(pushed.map(|(_, s)| s))).or_else(|| self.param_site(p));
        if let Some(s) = site {
            self.cx.bind_async_arg(arg, s);
        }
        site
    }

    /// A call through function value `f` with `args` is checked: where each argument's
    /// parameter type is written, when `f` is read from a site (`arg_site`). Returns how many
    /// entries were added, which the caller removes after the call.
    pub(crate) fn note_value_args(&mut self, f: &crate::hir::Expr, args: &[ast::Expr]) -> usize {
        // After a spread, an argument's position is not its parameter's (`expand_spreads`).
        if args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            return 0;
        }
        let Some(site) = self.site_of_value(f).or_else(|| self.elem_fn_site(f)) else {
            return 0;
        };
        let Some(written) = self.cx.fn_sites.param_types.get(&site) else {
            return 0;
        };
        let pairs: Vec<(Span, Span)> = (args.iter().zip(written.iter().copied()))
            .map(|(a, w)| (a.span, w))
            .collect();
        let n = pairs.len();
        self.cx.fn_sites.value_args.extend(pairs);
        n
    }

    /// The site of the function type of `f`, an element read by index from an array of
    /// functions in a variable, a field or a constant whose type is written (`routes[0]`).
    fn elem_fn_site(&self, f: &crate::hir::Expr) -> Option<Span> {
        use crate::hir::ExprKind as H;
        let mut base = f;
        while let H::Index { base: b, .. } = &base.kind {
            base = b;
        }
        if std::ptr::eq(base, f) {
            return None;
        }
        let range = match &base.kind {
            H::Local(l, _) => self.cx.written_range(self.f.locals.get(l.0 as usize)?.span),
            H::Global(d) => match self.cx.info.get(d.0 as usize)? {
                crate::defs::DefInfo::Global(g) => {
                    (self.cx.written_range(g.span)).or(g.src.ann.map(|t| t.span))
                }
                _ => None,
            },
            _ => None,
        }?;
        // `Handler[]` with `type Handler = …`: the site is in the body of the alias used there.
        self.cx.site_in(range, f.ty).or_else(|| {
            let uses = self.cx.fn_sites.alias_written.iter();
            (uses.filter(|(u, _)| u.file == range.file && u.lo >= range.lo && u.hi <= range.hi))
                .find_map(|(_, body)| self.cx.site_in(*body, f.ty))
        })
    }

    /// The site of parameter `p` of a function being called.
    pub(crate) fn param_site(&self, p: &crate::defs::ParamSig) -> Option<Span> {
        if !self.cx.fn_sites.by_file.contains_key(&p.span.file) {
            return None;
        }
        (self.cx.decl_site(p.span, p.ty)).or_else(|| self.cx.written_range(p.span))
    }
}

#[cfg(test)]
mod tests {
    use velt_common::{FileId, Span};

    use crate::ctx::Ctx;
    use crate::hir::{TyId, TyKind};

    /// Two closures made at one span (a signature's adapters) throw into different sites; a
    /// check without variables picks, from the sites earlier checks found for that span, the one
    /// the closure's type is a value of: `(string) => number`, an instance of `(...args: A) =>
    /// R`, not of `(ctx: number, ...args: number[]) => R` (#3033).
    #[test]
    fn a_closure_made_at_a_shared_span_throws_into_the_site_its_type_is_an_instance_of() {
        let mut cx = Ctx::new(&[], 0);
        let ty = &mut cx.ty;
        let (a, r) = (ty.intern(TyKind::Param(0)), ty.intern(TyKind::Param(1)));
        let (never, f64_, str_) = (ty.never, ty.f64, ty.str_);
        let numbers = ty.intern(TyKind::Array(f64_));
        let rest_site = ty.intern(TyKind::FnPtr {
            params: vec![a],
            ret: r,
            throws: never,
            rest: true,
        });
        let setup_site = ty.intern(TyKind::FnPtr {
            params: vec![f64_, numbers],
            ret: r,
            throws: never,
            rest: true,
        });
        let used = ty.intern(TyKind::FnPtr {
            params: vec![str_],
            ret: f64_,
            throws: never,
            rest: false,
        });
        let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
        let (closures, setup, factory) = (at(0), at(100), at(200));
        cx.fn_sites.sites = vec![(setup, setup_site), (factory, rest_site)];
        (cx.fn_sites.seeds.closure_targets).insert(closures, vec![setup, factory]);
        assert_eq!(cx.earlier_closure_sites(closures, used), [factory]);
        // No earlier site for the span, or none the type is a value of: none.
        assert_eq!(cx.earlier_closure_sites(at(300), used), []);
        (cx.fn_sites.seeds.closure_targets).insert(closures, vec![setup]);
        assert_eq!(cx.earlier_closure_sites(closures, used), []);
    }

    /// Two sites written alike (`(...args: A) => R | Promise<R>` as an interface's call
    /// signature and as its method's result): a conversion's adapter at their shared span, of
    /// a type that is an instance of both, throws into both, since its type can't tell which is
    /// its own (sigx's `ServerFnDataRef`, #4823). Only the first got its errors, and the other's
    /// set never grew.
    #[test]
    fn an_adapter_of_sites_written_alike_throws_into_each_of_them() {
        let mut cx = Ctx::new(&[], 0);
        let ty = &mut cx.ty;
        let (a, r) = (ty.intern(TyKind::Param(0)), ty.intern(TyKind::Param(1)));
        let (never, f64_) = (ty.never, ty.f64);
        let written = ty.intern(TyKind::FnPtr {
            params: vec![a],
            ret: r,
            throws: never,
            rest: true,
        });
        let used = ty.intern(TyKind::FnPtr {
            params: vec![],
            ret: f64_,
            throws: never,
            rest: false,
        });
        let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
        let (adapters, call, with_result) = (at(0), at(100), at(200));
        cx.fn_sites.sites = vec![(call, written), (with_result, written)];
        (cx.fn_sites.seeds.closure_targets).insert(adapters, vec![call, with_result]);
        assert_eq!(
            cx.earlier_closure_sites(adapters, used),
            [call, with_result]
        );
    }

    /// A method whose result is written with a type parameter rest (`with(o: Opts): (...args:
    /// A) => R`): its adapter at `A = []` has type `(o: Opts) => () => number`, an instance of
    /// the method's site one level in, and throws into it (sigx's `ServerFnDataRef.with`,
    /// #4823). Only the outer function type's rest was matched, so it found no site.
    #[test]
    fn an_adapter_of_a_method_returning_a_rest_form_throws_into_its_site() {
        let mut cx = Ctx::new(&[], 0);
        let ty = &mut cx.ty;
        let (a, r) = (ty.intern(TyKind::Param(0)), ty.intern(TyKind::Param(1)));
        let (never, f64_, str_) = (ty.never, ty.f64, ty.str_);
        let mut fn_ty = |params: Vec<TyId>, ret: TyId, rest: bool| {
            ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws: never,
                rest,
            })
        };
        let written = fn_ty(vec![a], r, true);
        let method = fn_ty(vec![str_], written, false);
        let instance = fn_ty(vec![], f64_, false);
        let used = fn_ty(vec![str_], instance, false);
        let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
        let (adapter, with) = (at(0), at(100));
        cx.fn_sites.sites = vec![(with, method)];
        (cx.fn_sites.seeds.closure_targets).insert(adapter, vec![with]);
        assert_eq!(cx.earlier_closure_sites(adapter, used), [with]);
    }

    /// One closure made at a span (a conversion out of `any` to a function type) stands for
    /// every site of that type: of the hooks written alike, the one whose set already grew has a
    /// type of its own, and the closure throws into the others, not into the first hook that
    /// matches by shape (#3041).
    #[test]
    fn a_closure_shared_by_sites_of_its_type_throws_into_each_of_them() {
        let mut cx = Ctx::new(&[], 0);
        let ty = &mut cx.ty;
        let (never, f64_, unit, grown_err) = (ty.never, ty.f64, ty.unit, ty.str_);
        let mut hook = |throws| {
            ty.intern(TyKind::FnPtr {
                params: vec![f64_],
                ret: unit,
                throws,
                rest: false,
            })
        };
        let (plain, grown) = (hook(never), hook(grown_err));
        let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
        let (view, created, mounted, updated) = (at(0), at(100), at(200), at(300));
        cx.fn_sites.sites = vec![(created, grown), (mounted, plain), (updated, plain)];
        (cx.fn_sites.seeds.closure_targets).insert(view, vec![created, mounted, updated]);
        assert_eq!(cx.earlier_closure_sites(view, plain), [mounted, updated]);
        // Without a site of the type itself, the first the type is a value of, as before.
        cx.fn_sites.sites = vec![(created, grown)];
        assert_eq!(cx.earlier_closure_sites(view, plain), [created]);
    }

    /// A closure passed where a function type is written, of another type that TypeScript
    /// accepts there (an optional parameter where the site's is required, any type where the
    /// site has a type parameter, a result that is one member of the site's), throws into that
    /// site, which an earlier check found it stored into: sigx's `setDefaultMount` closure and
    /// `MountFn` (#3040). One the site's type doesn't take throws into none of them.
    #[test]
    fn a_closure_of_a_type_its_site_takes_throws_into_that_site() {
        let mut cx = Ctx::new(&[], 0);
        let ty = &mut cx.ty;
        let (never, unit, f64_, str_, bool_) = (ty.never, ty.unit, ty.f64, ty.str_, ty.bool_);
        let mut fn_ty = |params: Vec<TyId>, ret: TyId| {
            ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws: never,
                rest: false,
            })
        };
        let unmount = fn_ty(vec![], unit);
        let (t0, ctx) = (cx.ty.intern(TyKind::Param(0)), f64_);
        let (maybe_unmount, maybe_ctx) = (cx.ty.option(unmount), cx.ty.option(ctx));
        let at = |lo: u32| Span::new(FileId(0), lo, lo + 10);
        let (closure, mount_fn) = (at(0), at(100));
        let mut fn_ty = |params: Vec<TyId>, ret: TyId| {
            cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws: never,
                rest: false,
            })
        };
        // `(element: string, container: C, ctx: Ctx) => (() => void) | null`
        let site = fn_ty(vec![str_, t0, ctx], maybe_unmount);
        // `(el: string, container: string, ctx?: Ctx) => () => void`
        let used = fn_ty(vec![str_, str_, maybe_ctx], unmount);
        // `(el: boolean, …)`: the site's `string` is no boolean.
        let other = fn_ty(vec![bool_, str_, maybe_ctx], unmount);
        // Fewer parameters than the site's: TypeScript takes it too.
        let fewer = fn_ty(vec![str_], unmount);
        // More parameters than the site's: a call through the site would leave one out.
        let more = fn_ty(vec![str_, str_, maybe_ctx, f64_], unmount);
        cx.fn_sites.sites = vec![(mount_fn, site)];
        (cx.fn_sites.seeds.closure_targets).insert(closure, vec![mount_fn]);
        assert_eq!(cx.earlier_closure_sites(closure, used), [mount_fn]);
        assert_eq!(cx.earlier_closure_sites(closure, fewer), [mount_fn]);
        assert_eq!(cx.earlier_closure_sites(closure, other), []);
        assert_eq!(cx.earlier_closure_sites(closure, more), []);
        // Only a site an earlier check found the closure stored into.
        assert_eq!(cx.earlier_closure_sites(at(200), used), []);
    }
}
