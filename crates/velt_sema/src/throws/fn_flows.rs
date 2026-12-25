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

    /// `from`, a function returning a promise, is stored as a `to` whose parameters need a
    /// wrapper: when its promise gives the same value and rejects with more than `to`'s says,
    /// add those errors to the site `to` is written at, or, when that isn't known, to the sites
    /// it may come from, as [`Self::fn_throws_differ`] does for a value that needs none. True when
    /// a site took them.
    pub(crate) fn seed_rejections(&mut self, from: TyId, to: TyId) -> bool {
        let promise = |cx: &Self, t: TyId| match *cx.ty.kind(t) {
            TyKind::FnPtr { ret, .. } => match *cx.ty.kind(ret) {
                TyKind::Promise(v, e) => Some((v, e)),
                _ => None,
            },
            _ => None,
        };
        let (Some((v, e)), Some((w, f))) = (promise(self, from), promise(self, to)) else {
            return false;
        };
        if v != w || self.error_outside(Some(f), Some(e)).is_none() {
            return false;
        }
        let site = self.target_site(to);
        self.seed_fn_sites(to, e, site, Some(from))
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
        let t = self.promise_member(t).unwrap_or(t);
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

    /// The one promise (or generator) among the members of the written union `t` (`T |
    /// Promise<T>`), as [`Ctx::promise_part`] has it: what is stored into such a place rejects
    /// there.
    fn promise_member(&self, t: TyId) -> Option<TyId> {
        let (d, args) = self.union_def(t)?;
        if !args.is_empty() {
            return None;
        }
        let members = self.enum_info(d)?.variants.iter().map(|v| v.payload[0]);
        let mut promises = members.filter(|m| self.takes_rejections(*m));
        match (promises.next(), promises.next()) {
            (Some(p), None) => Some(p),
            _ => None,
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

    /// Where a value stored into the parameter, field or variable declared at `name` with type `t`
    /// goes: its site ([`Self::decl_site`]), else the type written there, which has the sites of
    /// the functions and promises in it (an array, a record or a tuple of them).
    pub(crate) fn store_site(&self, name: Span, t: TyId) -> Option<Span> {
        self.decl_site(name, t).or_else(|| self.written_range(name))
    }

    /// The site of the function type `t` made at `at` itself (a method's type in a `Partial`,
    /// `crate::utility_partial`), else where the declaration named there writes it.
    pub(crate) fn made_site(&self, at: Span, t: TyId) -> Option<Span> {
        let core = self.site_core(t);
        let made = (self.fn_sites.by_file.get(&at.file).into_iter().flatten())
            .any(|&i| self.fn_sites.sites[i] == (at, core));
        match made {
            true => Some(at),
            false => self.decl_site(at, t),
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
            true => self.promise_site_named(s, to),
            false => None,
        }
    }

    /// [`Ctx::promise_site_in`] of the type written at `range`, or of the body of the alias it
    /// names (`type MaybeP<T> = T | Promise<T>`, `const v: MaybeP<number> = f()`).
    fn promise_site_named(&self, range: Span, to: TyId) -> Option<Span> {
        let mut at = range;
        // An alias may name another.
        for _ in 0..16 {
            if let Some(s) = self.promise_site_in(at, to) {
                return Some(s);
            }
            at = *(self.fn_sites.alias_written.get(&at)).filter(|&&body| body != at)?;
        }
        None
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

    /// Each site whose values are stored into another, with that one.
    pub(super) fn site_flows(&self) -> impl Iterator<Item = (Span, Span)> + '_ {
        let flows = self.fn_sites.flows.iter();
        flows.flat_map(|(&from, to)| to.iter().map(move |&to| (from, to)))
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
            let made = self.fn_sites.target_defs.entry((span, s)).or_default();
            made.insert(d);
        }
    }

    /// Closure `d` was made by a check that is undone, and another closure may be made in its
    /// definition: where `d` throws into and whether it ends in a rest parameter don't hold for
    /// that one (`body::recheck`). Nor does its site for the closures at its span in the next
    /// check: what the closure of the overload taken throws would go to the parameter type of
    /// one that was tried before it, and never reach its own (#5487).
    pub(crate) fn forget_closure_def(&mut self, d: DefId) {
        self.fn_sites.rest_closures.remove(&d);
        let Some(s) = self.fn_sites.closure_defs.remove(&d) else {
            return;
        };
        let span = self.fn_info(d).span;
        let Some(made) = self.fn_sites.target_defs.get_mut(&(span, s)) else {
            return;
        };
        made.remove(&d);
        if !made.is_empty() {
            return;
        }
        self.fn_sites.target_defs.remove(&(span, s));
        let targets = &mut self.fn_sites.found.closure_targets;
        if let Some(known) = targets.get_mut(&span) {
            known.retain(|&k| k != s);
            if known.is_empty() {
                targets.remove(&span);
            }
        }
    }

    /// The closure made at `span` also stands for those an earlier check made at `others`, when
    /// their types differed: it throws into their sites too. (Found for the first only, each
    /// check would settle one of them.)
    pub(crate) fn note_shared_closure(&mut self, span: Span, others: impl Iterator<Item = Span>) {
        let known = self.fn_sites.shared_closures.entry(span).or_default();
        for s in others.filter(|s| *s != span) {
            if !known.contains(&s) {
                known.push(s);
            }
        }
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
        // An `async` arrow passed where `() => T | Promise<T>` is expected rejects into that
        // `Promise<T>` (`bind_async_arg`). What earlier checks found at its span is where the
        // wrapper around it throws, which is made there too.
        if let Some(s) = self
            .promise_site_at(span)
            .filter(|_| self.fn_info(d).is_async)
        {
            return vec![s];
        }
        let earlier = self.earlier_closure_sites(span, used_as);
        if self.dynamic_fn_closures.contains(&d) {
            let own = self.sites_beside(&earlier, used_as);
            if !own.is_empty() {
                return own;
            }
        }
        match earlier.is_empty() {
            true => self.closure_site(d).into_iter().collect(),
            false => earlier,
        }
    }

    /// The site the closure at `span` was created for, when it is a promise type's.
    fn promise_site_at(&self, span: Span) -> Option<Span> {
        let s = *self.fn_sites.closure_sites.get(&span)?;
        self.is_promise_site(s).then_some(s)
    }

    /// The sites of `used_as`, for a closure calling an `any` as a `used_as`: those of that type
    /// and those it is an instance of, when none of the sites `earlier` checks found at its span
    /// has that type. Every function type a write through `any` may convert to has such a closure
    /// at the same span (`dynamic_write_views`), so those sites may be another closure's:
    /// `(x: T) => void` matches `(f: () => void) => void` too. Its errors would go there and never
    /// reach the member that takes the function.
    fn sites_beside(&self, earlier: &[Span], used_as: TyId) -> Vec<Span> {
        let sites = &self.fn_sites.sites;
        if sites
            .iter()
            .any(|&(s, g)| g == used_as && earlier.contains(&s))
        {
            return vec![];
        }
        (sites.iter())
            .filter(|&&(_, g)| g == used_as || self.instance_with_errors(g, used_as))
            .map(|&(s, _)| s)
            .collect()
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
        let shared = self.fn_sites.shared_closures.get(&span);
        let spans = std::iter::once(&span).chain(shared.into_iter().flatten());
        let targets = &self.fn_sites.seeds.closure_targets;
        let earlier: Vec<Span> = spans
            .filter_map(|s| targets.get(s))
            .flatten()
            .copied()
            .collect();
        if earlier.is_empty() {
            return vec![];
        }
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
        let set = self.fn_sites.held_by(from).cloned().unwrap_or_default();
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
            let is_let = self.fn_sites.let_key(s).is_some();
            let set = self.fn_sites.held_by(s).map_or(&[][..], |v| v);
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
            if is_let && grew {
                let held = self.fn_sites.let_sets.entry(s).or_default();
                held.extend(new);
                self.fn_sites.indirect_sites.clear();
                work.extend(self.fn_sites.flows.get(&s).into_iter().flatten().copied());
                continue;
            }
            if grew {
                self.fn_sites.found.origins.added(s, &new);
            }
            self.fn_sites.found.sites.entry(s).or_default().extend(new);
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
        let ps = self.fn_sites.held_by(s).cloned().unwrap_or_default();
        let ms: Vec<TyId> = ps.iter().filter_map(|p| self.unport(p)).collect();
        let e = self.error_union(&ms);
        self.fn_sites.indirect_sites.insert(s, e);
        e
    }
}

impl super::fn_types::FnSites {
    /// The name of the `let` that place `s` is (or whose calls' errors it holds), if it is one's.
    fn let_key(&self, s: Span) -> Option<Span> {
        let name = match is_call_site(s) {
            true => super::fn_types::call_site(s),
            false => s,
        };
        self.let_sets.contains_key(&name).then_some(name)
    }

    /// What is stored into site `s`, or into the `let` named there, as found so far.
    fn held_by(&self, s: Span) -> Option<&Vec<Portable>> {
        self.let_sets.get(&s).or_else(|| self.found.sites.get(&s))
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

    /// Where a value assigned to `place` goes: its site, else the type its declaration writes
    /// ([`Ctx::store_site`]).
    pub(crate) fn place_site(&self, place: &crate::hir::Expr) -> Option<Span> {
        use crate::hir::ExprKind as H;
        self.site_of_value(place).or_else(|| match &place.kind {
            H::Local(l, _) => {
                let def = self.f.locals.get(l.0 as usize)?;
                self.cx.store_site(def.span, def.ty)
            }
            H::Global(d) => {
                let g = self.cx.global(*d)?;
                self.cx.store_site(g.span, g.ty)
            }
            H::Field { base, index, .. } => {
                let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
                    return None;
                };
                let f = self.cx.adt(*d)?.fields.get(*index as usize)?;
                self.cx.store_site(f.span, f.declared)
            }
            H::Index { base, .. } => self.place_site(base),
            _ => None,
        })
    }

    /// The site of local `l` (through the captures of the enclosing closures).
    fn local_site(&self, l: crate::hir::LocalId) -> Option<Span> {
        let (f, l) = self.local_frame(l)?;
        let def = f.locals.get(l.0 as usize)?;
        self.cx.decl_site(def.span, def.ty)
    }

    /// Store `h` (already checked) into site `to`: values read from its own site flow there.
    pub(crate) fn flow_into(&mut self, h: &crate::hir::Expr, to: Option<Span>) {
        if let Some(to) = to {
            let at = match &h.kind {
                crate::hir::ExprKind::Closure(c) => Some(self.cx.fn_info(*c).span),
                _ => None,
            };
            self.cx.bind_stored_fn(at, h.ty, to);
            self.note_value_store(h, to);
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
        let through = self.written_arg_site(arg);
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
            return self.note_closure_args(f, args);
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
mod tests;
