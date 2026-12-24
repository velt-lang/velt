//! Inferred rejection types of promise types written without one (https://veltlang.com/docs/reference/async/
//! "Errors").
//!
//! TypeScript's `Promise<T>` may reject with any value, so a `Promise<T>` written without an
//! error type in a user module is a site, as a function type written without `throws` is
//! (`fn_types`): a promise that rejects with `E`, stored where the site's type is expected (a
//! returned value, a typed variable or field, an argument, an element pushed to a typed array or
//! set as a typed `Map`'s value), adds `E` to that site's set, and the program is checked again
//! with `Promise<T, E>` written there, so awaiting a value of that type throws `E`. Only a store
//! into a known site counts: matched by type, the errors would reach every `Promise<T>` of the
//! program. The result type of an async function is no site: its errors are what its body
//! throws. A `new Promise(…)` or `Promise.withResolvers<T>()` without a written error type
//! rejects with what its `reject` is called with, once its promise is stored into a site.
//! A program that stores no rejecting promise into such a type is checked once, with every site
//! `never`.

use velt_common::Span;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The type written in a declaration's initializer that the declared value has (`new
/// Map<string, Promise<T>>()`, `[] as Promise<T>[]`): where its sites are.
pub(crate) fn written_init_type(e: &ast::Expr) -> Option<&ast::TypeExpr> {
    match &e.kind {
        ast::ExprKind::New { class, .. } => Some(class),
        ast::ExprKind::Cast { ty, .. } => Some(ty),
        ast::ExprKind::Paren(inner) => written_init_type(inner),
        _ => None,
    }
}

impl Ctx<'_> {
    /// The rejection type of `Promise<payload>` written at `span` in module `module` without an
    /// error type: what is stored into it (`never` until something is), recording the site.
    pub(crate) fn promise_site(&mut self, payload: TyId, span: Span, module: usize) -> TyId {
        let never = self.ty.never;
        let user = self.scopes.get(module).is_some_and(|s| !s.is_std);
        if !user || span == Span::DUMMY || self.fn_sites.async_ret {
            return self.ty.intern(TyKind::Promise(payload, never));
        }
        // A check with error-set variables gives the site one where it may have one
        // (`promise_vars`), interned after the type as written, as for a function type.
        if self.fn_sites.user_vars && self.fn_sites.promise_var_at == Some(span) {
            let plain = self.ty.intern(TyKind::Promise(payload, never));
            if let Some(v) = self.site_var(span, module) {
                let t = self.ty.intern(TyKind::Promise(payload, v));
                self.record_fn_site(span, module, t);
                self.fn_sites.var_sets.note_written(t, plain);
                return t;
            }
        }
        let e = self.site_error(span, module).unwrap_or(never);
        let t = self.ty.intern(TyKind::Promise(payload, e));
        self.record_fn_site(span, module, t);
        t
    }

    /// The written result type `t` of a function, `is_async`: then its `Promise<T>` is no site;
    /// `is_generator`: then its `Generator<T>` / `AsyncGenerator<T>` is none (`generator_sites`).
    pub(crate) fn resolve_async_aware(
        &mut self,
        t: &ast::TypeExpr,
        env: &crate::resolve::TyEnv,
        is_async: bool,
        is_generator: bool,
    ) -> TyId {
        let outer = std::mem::replace(&mut self.fn_sites.async_ret, is_async);
        let outer_gen = std::mem::replace(&mut self.fn_sites.generator_ret, is_generator);
        let r = self.resolve_type(t, env);
        self.fn_sites.async_ret = outer;
        self.fn_sites.generator_ret = outer_gen;
        r
    }

    /// A promise of type `from` is stored as a value of promise type `to`, which does not allow
    /// what it rejects with: when `to` is the site the value is stored into, add those errors to
    /// it, so the program is checked again with them. False when the store is reported instead
    /// (no site, the last check, or an error type that can't be kept).
    pub(crate) fn seed_promise_site(&mut self, from: TyId, to: TyId) -> bool {
        if self.fn_sites.target.is_none() && self.fn_sites.closure_return.is_none() {
            return false;
        }
        let (Some(from), Some(to)) = (self.promise_part(from), self.promise_part(to)) else {
            // Promises inside the value (`Promise<T>[]`, `[Promise<T>, number]`,
            // `Box<Promise<T>>`): each one seeds the site written at its place (#4362), so
            // `[Promise<A>, Promise<B>]` takes the second element's errors into `Promise<B>`.
            let mut pairs = vec![];
            self.inner_promises(from, to, &mut pairs, &mut 0, 0);
            let places = (self.fn_sites.target).and_then(|r| self.positional_sites(r, to));
            let mut seeded = false;
            for (f, t, i) in pairs {
                let place = places.as_ref().and_then(|p| p.get(i).copied());
                let outer = self.fn_sites.target;
                self.fn_sites.target = place.or(outer);
                seeded |= self.seed_promise_site(f, t);
                self.fn_sites.target = outer;
            }
            return seeded;
        };
        let (Some(e), Some(f)) = (self.rejection_error(from), self.rejection_error(to)) else {
            return false;
        };
        if self.error_outside(Some(f), Some(e)).is_none() {
            return false;
        }
        if let Some(site) = self.target_site(to) {
            return self.seed_site_with(site, e);
        }
        // A closure's `return` without a written result: its errors go where the closure is
        // stored, once that is known ([`Ctx::bind_stored_fn`]).
        if let Some(at) = self.fn_sites.closure_return {
            self.fn_sites.closure_rejects.push((at, e));
        }
        false
    }

    /// An `any` is converted to `to`, in a user module when `user`: where that is a `Promise<T>`
    /// written without an error type, the promise the `any` holds may reject with anything, so
    /// the site the value is stored into takes `any`'s error (#5489), as a function held as `any`
    /// does. Only in a program that converts to `any` a value holding a function that throws or
    /// a promise that rejects: awaiting such a promise is a call through `any` (`any_calls`). A
    /// type that names its errors is no such site.
    pub(crate) fn seed_any_promise(&mut self, to: TyId, user: bool) {
        let (Some(any), Some(p)) = (self.any_type(), self.promise_part(to)) else {
            return;
        };
        let Some(t) = self.ty.promise_payload(p) else {
            return;
        };
        if user {
            self.fn_sites.any_promises = true;
        }
        let from = self.ty.promise_rejecting(t, any);
        let outside = self.rejection_error(p);
        let outside = self.error_outside(outside, Some(any)).is_some();
        if !outside || !self.any_calls_now() {
            return;
        }
        // A site that has `any`'s errors in this check already, where this value's type has not
        // (`x ?? a.f()`, typed as `x` is): its type is another one's, which is not known.
        let had = (self.target_site(p)).is_some_and(|s| {
            let set = self.fn_sites.seeds.sites.get(&s).cloned();
            let any = self.port_thrown(any);
            any.is_some_and(|a| set.is_some_and(|v| v.contains(&a)))
        });
        if (!self.seed_promise_site(from, p) || had) && user {
            let closure = self.fn_sites.closure_return;
            self.fn_sites.any_loose.push((closure, p));
        }
    }

    /// An `any` is converted to `to`, which is or holds the generator types `gens`: a generator it
    /// holds may throw anything, so a type written without an error type takes `any`'s errors as
    /// for a promise ([`Self::seed_any_promise`]). `cast`: the type of the assertion that converts
    /// it, whose own sites take them.
    pub(crate) fn seed_any_generators(&mut self, to: TyId, gens: &[TyId], cast: Option<Span>) {
        let Some(any) = self.any_type() else {
            return;
        };
        self.fn_sites.any_promises = true;
        if !self.any_calls_now() {
            return;
        }
        let whole = self.promise_part(to);
        for &g in gens {
            let had = self.rejection_error(g);
            if self.error_outside(had, Some(any)).is_none() {
                continue;
            }
            if let Some(site) = cast.and_then(|c| self.promise_site_in(c, g)) {
                self.seed_site_with(site, any);
                continue;
            }
            let from = self.with_rejection_error(g, any);
            if whole != Some(g) || !self.seed_promise_site(from, g) {
                let closure = self.fn_sites.closure_return;
                self.fn_sites.any_loose.push((closure, g));
            }
        }
    }

    /// An `any` is converted to `to` in a user module: the promises among `to`'s members (`{ p:
    /// Promise<T> }`, `Record<string, Promise<T>>`, `Promise<T> | T`) may reject with anything, as
    /// one that is `to` itself may ([`Self::seed_any_promise`]). Those written in the assertion
    /// that converts it, or in the type of the place it is stored into, take `any`'s errors.
    /// `whole`: `to` itself too. Only in a program that may hold as `any` a promise that rejects
    /// ([`Self::note_held_promises`]), whose promises of these value types are then one type once
    /// lowered (`throws/one_promise.rs`).
    pub(crate) fn seed_held_promises(&mut self, to: TyId, whole: bool) {
        let Some(any) = self.any_type() else {
            return;
        };
        let itself = match self.union_members(to) {
            None if !whole => self.promise_part(to),
            _ => None,
        };
        let mut held = self.promises_in(to);
        held.retain(|&p| Some(p) != itself);
        if held.is_empty() || self.fn_sites.seeds.any_loose_off {
            return;
        }
        let known = self.fn_sites.seeds.any_rejects;
        if known {
            self.fn_sites.any_promises = true;
            let values: Vec<TyId> = (held.iter())
                .filter_map(|&p| self.ty.promise_payload(p))
                .collect();
            self.add_rejecting(&values);
            if !self.any_calls_now() {
                return;
            }
        }
        let range = self.cast_range.or(self.fn_sites.target);
        for p in held {
            let had = self.rejection_error(p);
            if self.error_outside(had, Some(any)).is_none() {
                continue;
            }
            let sites = range.map_or(vec![], |r| self.promise_sites_in(r, p));
            let closure = self.fn_sites.closure_return;
            self.fn_sites.held_promises.push((sites, closure, p));
        }
        if known {
            self.seed_held_sites();
        }
    }

    /// Gives the sites of the promises [`Self::seed_held_promises`] found `any`'s errors.
    pub(super) fn seed_held_sites(&mut self) {
        let held = std::mem::take(&mut self.fn_sites.held_promises);
        let Some(any) = self.any_type() else {
            return;
        };
        for (sites, closure, p) in held {
            if sites.is_empty() {
                self.fn_sites.any_loose.push((closure, p));
            }
            for s in sites {
                self.seed_site_with(s, any);
                // Without them where they give errors (`Ctx::without_any_calls`).
                self.fn_sites.found.any_loose = true;
            }
        }
    }

    /// May the program hold as `any` a promise that rejects ([`Self::note_held_promises`])?
    pub(crate) fn any_rejects(&self) -> bool {
        self.fn_sites.seeds.any_rejects
    }

    /// Adds `values` to `hir::Program::any_rejecting`.
    pub(crate) fn add_rejecting(&mut self, values: &[TyId]) {
        for &t in values {
            if !self.fn_sites.rejecting.contains(&t) {
                self.fn_sites.rejecting.push(t);
            }
        }
    }

    /// The promises held as `any` that this check converted to a `Promise<T>` with no site known
    /// for it (a field of an object that is returned, the right side of `??`, a closure in a
    /// field or an array: [`Self::seed_any_promise`]): every `Promise<T>` of that type written
    /// without an error type takes `any`'s errors, as a function type's site matched by shape
    /// does. Where that gives errors, the program is checked again without it
    /// (`Ctx::without_any_calls`).
    pub(super) fn seed_loose_promises(&mut self) {
        let loose = std::mem::take(&mut self.fn_sites.any_loose);
        let Some(any) = self.any_type().filter(|_| !loose.is_empty()) else {
            return;
        };
        // Not in a check with errors: they are the program's, or the next check has none and
        // finds these again. So a program with a type error is not checked more often for them.
        let errors = crate::error_count(self) > 0;
        if errors || self.fn_sites.seeds.any_loose_off || self.fn_sites.is_last() {
            return;
        }
        let types: rustc_hash::FxHashSet<TyId> = (loose.into_iter())
            .filter(|(c, _)| !c.is_some_and(|c| self.fn_sites.any_bound.contains(&c)))
            .map(|(_, p)| p)
            .collect();
        // One written with a type parameter (`type Loader<T> = { ready: Promise<T> }`), for a type
        // no site has as it is.
        let generic: Vec<TyId> = (types.iter().copied())
            .filter(|t| !self.fn_sites.sites.iter().any(|(_, g)| g == t))
            .collect();
        let sites: Vec<Span> = (self.fn_sites.sites.iter())
            .filter(|(_, g)| {
                types.contains(g)
                    || self.takes_rejections(*g)
                        && generic.iter().any(|&t| self.site_matches(*g, t, 0))
            })
            .map(|(s, _)| *s)
            .collect();
        for s in sites {
            self.seed_site_with(s, any);
            self.fn_sites.found.any_loose = true;
        }
    }

    /// Would a promise of type `from` stored as a value of promise type `to` seed `to`'s site
    /// ([`Self::seed_promise_site`]) with a rejection type that holds error-set variables
    /// (`const maybe: Promise<number> | null = p` with `p` from a call of a function whose
    /// `Promise<number>` result has one)? Such a store is converted as the types are written,
    /// the variables assumed empty, as a check without variables finds nothing to seed while
    /// their sets are empty; when one is not, the program is checked again with the solved
    /// sets, as a seed would make it (#3893).
    pub(crate) fn promise_store_of_vars(&mut self, from: TyId, to: TyId) -> bool {
        if !self.fn_sites.user_vars || self.fn_sites.target.is_none() || self.fn_sites.is_last() {
            return false;
        }
        let (Some(from), Some(to)) = (self.promise_part(from), self.promise_part(to)) else {
            return false;
        };
        let (Some(e), Some(f)) = (self.rejection_error(from), self.rejection_error(to)) else {
            return false;
        };
        self.mentions_err_var(e)
            && self.error_outside(Some(f), Some(e)).is_some()
            && self.target_site(to).is_some()
    }

    /// Add what `e` holds to site `site` (the program is checked again with it); false when the
    /// check is the last one or `e` can't be kept.
    pub(crate) fn seed_site_with(&mut self, site: Span, e: TyId) -> bool {
        if self.fn_sites.is_last() {
            return false;
        }
        // An error-set variable (a promise from a call through a function value) is only solved
        // after the bodies: check again with the sets written in, where it is a set.
        if self.mentions_err_var(e) {
            self.fn_sites.var_sets.unsupported = true;
            self.fn_sites.fallback();
            return true;
        }
        let mut members = vec![];
        for m in self.error_members(e) {
            match self.port_thrown(m) {
                Some(p) => members.push(p),
                None => return false,
            }
        }
        self.add_seed(site, members);
        // A check with error-set variables writes their solved sets into the seeds of the next
        // one only when it can't use them (`throws::vars`): this growth needs the next check.
        self.fn_sites.var_sets.unsupported = true;
        true
    }

    /// A value of type `found` is converted to `exp`, which is the open error type of a
    /// `new Promise` executor being checked or of a `Promise.withResolvers` (its `reject`'s
    /// parameter): add `found` to the site of that promise.
    pub(crate) fn seed_reject(&mut self, found: TyId, exp: TyId) -> bool {
        let sites: Vec<Span> = (self.fn_sites.rejects.iter())
            .filter(|(e, _)| *e == exp)
            .map(|(_, s)| *s)
            .collect();
        let mut seeded = false;
        for s in sites {
            seeded |= self.seed_site_with(s, found);
        }
        seeded
    }

    /// The `reject` function of a `new Promise` executor being checked or of a
    /// `Promise.withResolvers` (its parameter the promise's open error type), of type `found`,
    /// stored as a value of function type `to` (`let rejectLater: (e: unknown) => void;
    /// rejectLater = reject;`): a call through `to` rejects with its parameter's type, which is
    /// added to the promise's site, as a call of `reject` would add its argument's.
    pub(crate) fn seed_reject_fn(&mut self, found: TyId, to: TyId) -> bool {
        let TyKind::FnPtr { params: fp, .. } = self.ty.kind(found).clone() else {
            return false;
        };
        let to = self.ty.core(to).unwrap_or(to);
        let TyKind::FnPtr { params: tp, .. } = self.ty.kind(to).clone() else {
            return false;
        };
        let ([p], [q]) = (fp.as_slice(), tp.as_slice()) else {
            return false;
        };
        if !self.fn_sites.rejects.iter().any(|(e, _)| e == p) {
            return false;
        }
        self.seed_reject(*q, *p)
    }

    /// The result `have` of a method (its site `have_site`) and the result `want` of the
    /// interface or base method it implements or overrides (site `want_site`): promise types of
    /// one payload written without error types reject with the union of both, so each site
    /// takes the other's errors. True when the program is checked again with them (the
    /// mismatch is then not reported).
    pub(crate) fn unify_promise_results(
        &mut self,
        (have, have_site): (TyId, Option<Span>),
        (want, want_site): (TyId, Option<Span>),
    ) -> bool {
        let (&TyKind::Promise(a, e), &TyKind::Promise(b, f)) =
            (self.ty.kind(have), self.ty.kind(want))
        else {
            return false;
        };
        let (Some(hs), Some(ws)) = (have_site, want_site) else {
            return false;
        };
        if a != b || e == f || self.fn_sites.is_last() {
            return false;
        }
        // The sets as found so far (classes are not portable yet while signatures are collected).
        self.site_flow(hs, ws);
        self.site_flow(ws, hs);
        self.fn_sites.var_sets.unsupported = true;
        self.fn_sites.grew
    }

    /// `t` without its nothings, or the promise type of an array's elements or a `Map`'s values:
    /// the type of the site a value of type `t` is stored into or read from.
    pub(super) fn site_core(&self, t: TyId) -> TyId {
        let t = self.ty.core(t).unwrap_or(t);
        let mut cur = t;
        for _ in 0..8 {
            let inner = match self.ty.kind(cur) {
                TyKind::Array(e) => *e,
                TyKind::Adt(d, args)
                    if args.len() == 2
                        && (Some(*d) == self.prelude_adt("Map")
                            || Some(*d) == self.prelude_adt("Record")) =>
                {
                    args[1]
                }
                TyKind::Adt(d, args) if args.len() == 1 && Some(*d) == self.prelude_adt("Set") => {
                    args[0]
                }
                _ => return t,
            };
            cur = self.ty.core(inner).unwrap_or(inner);
            if self.takes_rejections(cur) {
                return cur;
            }
        }
        t
    }

    /// The promise (or generator) types at the same places of `from` and `to`, through arrays,
    /// tuples, a generic class's arguments and two object types' fields of one name (`null` and
    /// `undefined` allowed), into `out`, each with its place: how many promises of `to`
    /// ([`Self::rejection_places`]) come before it.
    fn inner_promises(
        &mut self,
        from: TyId,
        to: TyId,
        out: &mut Vec<(TyId, TyId, usize)>,
        at: &mut usize,
        depth: u32,
    ) {
        let from = self.ty.core(from).unwrap_or(from);
        let to = self.ty.core(to).unwrap_or(to);
        if self.takes_rejections(to) {
            if from != to && self.takes_rejections(from) {
                out.push((from, to, *at));
            }
            *at += 1;
            return;
        }
        let pairs: Vec<(TyId, TyId)> = match (self.ty.kind(from), self.ty.kind(to)) {
            _ if depth > 8 || from == to => vec![],
            (&TyKind::Array(a), &TyKind::Array(b)) => vec![(a, b)],
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) if xs.len() == ys.len() => {
                xs.iter().copied().zip(ys.iter().copied()).collect()
            }
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if d == e && xs.len() == ys.len() => {
                xs.iter().copied().zip(ys.iter().copied()).collect()
            }
            // `{ p: Promise<never, Error> }` stored as a `{ p: Promise<T> }`.
            (TyKind::Adt(..), TyKind::Adt(..))
                if self.is_object_type(from) && self.is_object_type(to) =>
            {
                self.object_field_pairs(from, to)
            }
            // `[() => Promise<never, E>, number]` stored as a `[() => Promise<T>, number]`: the
            // promise the function returns (#4941).
            (&TyKind::FnPtr { ret: a, .. }, &TyKind::FnPtr { ret: b, .. }) => vec![(a, b)],
            _ => vec![],
        };
        if pairs.is_empty() {
            *at += self.rejection_places(to, depth);
        }
        for (a, b) in pairs {
            self.inner_promises(a, b, out, at, depth + 1);
        }
    }

    /// The types of `to`'s fields, in order, each with the type of `from`'s field of that name
    /// (all of `to`'s fields, or none when `from` lacks one).
    fn object_field_pairs(&mut self, from: TyId, to: TyId) -> Vec<(TyId, TyId)> {
        let (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) =
            (self.ty.kind(from).clone(), self.ty.kind(to).clone())
        else {
            return vec![];
        };
        let fields = |s: &Self, d| s.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
        let (fs, gs) = (fields(self, d), fields(self, e));
        let mut out = vec![];
        for g in &gs {
            let Some(f) = fs.iter().find(|f| f.name == g.name) else {
                return vec![];
            };
            out.push((self.subst(f.ty, &xs), self.subst(g.ty, &ys)));
        }
        out
    }

    /// How many promise (or generator) types `t` holds where [`Self::inner_promises`] looks:
    /// itself, or through arrays, tuples and a class's type arguments.
    fn rejection_places(&self, t: TyId, depth: u32) -> usize {
        let t = self.ty.core(t).unwrap_or(t);
        if self.takes_rejections(t) {
            return 1;
        }
        if depth > 8 {
            return 0;
        }
        match self.ty.kind(t) {
            &TyKind::Array(e) | &TyKind::FnPtr { ret: e, .. } => {
                self.rejection_places(e, depth + 1)
            }
            TyKind::Tuple(xs) | TyKind::Adt(_, xs) => xs
                .iter()
                .map(|&x| self.rejection_places(x, depth + 1))
                .sum(),
            _ => 0,
        }
    }

    /// The sites written within `range` (the type of a value of type `to`) at the places of
    /// `to`'s promises, in order: when there is one written site per place, not inside another
    /// (`[Promise<A>, Promise<B>]`). None otherwise (an alias, a promise in a function type),
    /// where a site is matched by shape ([`Self::promise_site_in`]).
    pub(crate) fn positional_sites(&self, range: Span, to: TyId) -> Option<Vec<Span>> {
        let ids = self.fn_sites.by_file.get(&range.file)?;
        let mut sites: Vec<Span> = (ids.iter().map(|&i| self.fn_sites.sites[i]))
            .filter(|(s, g)| s.lo >= range.lo && s.hi <= range.hi && self.takes_rejections(*g))
            .map(|(s, _)| s)
            .collect();
        sites.sort_by_key(|s| (s.lo, std::cmp::Reverse(s.hi)));
        sites.dedup();
        let mut top: Vec<Span> = vec![];
        for s in sites {
            if top.last().is_none_or(|t| s.lo >= t.hi) {
                top.push(s);
            }
        }
        (top.len() == self.rejection_places(to, 0) && top.len() > 1).then_some(top)
    }

    /// The part of `range` (the type written for a tuple of type `tuple`) holding each
    /// element's promise sites: what a promise stored into that element seeds. None for an
    /// element without one, or when the sites don't line up ([`Self::positional_sites`]).
    pub(crate) fn element_ranges(&self, range: Span, tuple: TyId) -> Option<Vec<Option<Span>>> {
        let TyKind::Tuple(ts) = self.ty.kind(self.ty.core(tuple).unwrap_or(tuple)).clone() else {
            return None;
        };
        let sites = self.positional_sites(range, tuple)?;
        let mut at = 0;
        let mut out = vec![];
        for t in ts {
            let n = self.rejection_places(t, 1);
            out.push((n > 0).then(|| Span {
                file: range.file,
                lo: sites[at].lo,
                hi: sites[at + n - 1].hi,
            }));
            at += n;
        }
        Some(out)
    }

    /// The promise (or generator) type `t` is or holds as its one such member (`T | Promise<T>`).
    pub(crate) fn promise_part(&mut self, t: TyId) -> Option<TyId> {
        let t = self.ty.core(t).unwrap_or(t);
        if self.takes_rejections(t) {
            return Some(t);
        }
        let ms = self.union_members(t)?;
        let mut ps = ms.into_iter().filter(|m| self.takes_rejections(*m));
        match (ps.next(), ps.next()) {
            (Some(p), None) => Some(p),
            _ => None,
        }
    }
}

impl crate::body::FnCx<'_, '_> {
    /// Function value `h` is about to be wrapped for the function type it is stored as: what an
    /// `async` arrow rejects with goes into the promise type written there (`() => Promise<T |
    /// null>`), since the wrapper, made at the arrow's span, takes its place.
    pub(crate) fn bind_async_value(&mut self, h: &crate::hir::Expr) {
        if let (crate::hir::ExprKind::Closure(c), Some(site)) = (&h.kind, self.cx.fn_sites.target) {
            if self.cx.fn_info(*c).is_async {
                self.cx.bind_async_fn(h.span, site);
            }
        }
    }

    /// [`Self::note_value_args`] of a call of `f`, a local `const` holding an arrow (`const w =
    /// async (p: Promise<T>) => …; w(x)`): the arrow's parameters that take a promise, as a
    /// call of a declared function has them (#5489).
    pub(super) fn note_closure_args(&mut self, f: &crate::hir::Expr, args: &[ast::Expr]) -> usize {
        let crate::hir::ExprKind::Local(l, _) = &f.kind else {
            return 0;
        };
        let Some(&d) = self.f.closure_consts.get(l) else {
            return 0;
        };
        let pairs: Vec<(Span, Span)> = (args.iter().zip(&self.cx.fn_info(d).params))
            .filter(|(_, p)| self.cx.rejection_places(p.ty, 0) > 0)
            .filter_map(|(a, p)| Some((a.span, self.param_site(p)?)))
            .collect();
        let n = pairs.len();
        self.cx.fn_sites.value_args.extend(pairs);
        n
    }

    /// The value argument of `xs.push(v)`, `xs.unshift(v)` or `m.set(k, v)` on an array or
    /// `Map` of promises whose type is a site: that argument's span and the site.
    pub(crate) fn stored_arg_site(
        &self,
        recv: &crate::hir::Expr,
        name: &str,
        args: &[ast::Expr],
    ) -> Option<(Span, Span)> {
        let arg = match (name, args) {
            ("set", [_, v]) | (_, [v]) => v,
            _ => return None,
        };
        // `xs.push((p))`: the checked argument is what the parentheses hold.
        let mut arg = arg;
        while let ast::ExprKind::Paren(inner) = &arg.kind {
            arg = inner;
        }
        // The receiver's site, or where its type is written (`new Box<Promise<T>>()`: a
        // parameter typed by a type argument of the receiver's class).
        let site = self.site_of_value(recv).or_else(|| match &recv.kind {
            crate::hir::ExprKind::Local(l, _) => {
                let def = self.f.locals.get(l.0 as usize)?;
                self.cx.written_range(def.span)
            }
            _ => None,
        })?;
        Some((arg.span, site))
    }

    /// The error type of `new Promise<T>(…)` or `Promise.withResolvers<T>()` at `span` without
    /// a written one (`e`, from the expected type or `never`): it is a site of its own, which
    /// takes what `reject` is called with ([`Ctx::seed_reject`]). Returns the error type and
    /// whether `reject`'s parameter was registered (the caller pops it after an executor).
    pub(crate) fn open_reject(&mut self, t: TyId, e: TyId, span: Span) -> (TyId, bool) {
        // Expected as a promise type with an error-set variable: it rejects into that variable
        // (`promise_vars`).
        if self.cx.fn_sites.user_vars && self.cx.is_err_var(e) {
            self.cx.fn_sites.rejects.push((e, span));
            return (e, true);
        }
        let own = self.cx.promise_site(t, span, self.module);
        let Some(own_e) = self.cx.ty.promise_error(own) else {
            return (e, false);
        };
        if !self.cx.fn_sites.by_file.contains_key(&span.file) {
            return (e, false);
        }
        let e = self.cx.join_errors(Some(e), Some(own_e)).unwrap_or(e);
        self.cx.fn_sites.rejects.push((e, span));
        (e, true)
    }
}

impl crate::body::FnCx<'_, '_> {
    /// `{ list: [] as Promise<T>[] }`: the type of a field of anonymous object type `def` is
    /// written in its value, where its sites are.
    pub(crate) fn note_anon_written<'e>(
        &mut self,
        def: crate::hir::DefId,
        values: impl Iterator<Item = Option<&'e ast::Expr>>,
    ) {
        for (i, value) in values.enumerate() {
            if let Some(t) = value.and_then(written_init_type) {
                let at = (def, i as u32);
                self.cx.fn_sites.anon_written.entry(at).or_insert(t.span);
            }
        }
    }
}

impl Ctx<'_> {
    /// The executor `d` of the `new Promise` at `site`, whose errors are inferred: what `d` throws
    /// rejects that promise.
    pub(crate) fn throws_into_promise(&mut self, d: crate::hir::DefId, site: Span) {
        let span = self.fn_info(d).span;
        self.fn_sites.closure_sites.insert(span, site);
    }

    /// The value at `arg` is stored into site `site`: when it is an async closure checked for
    /// a function type with a promise member in its result (`() => T | Promise<T>`), what it
    /// rejects with goes into the site of that `Promise<T>` written in the site's type.
    pub(crate) fn bind_async_arg(&mut self, arg: Span, site: Span) {
        let Some(i) = self.fn_sites.async_args.iter().position(|(a, _)| *a == arg) else {
            return;
        };
        let (_, at) = self.fn_sites.async_args[i];
        if self.bind_async_fn(at, site) {
            self.fn_sites.async_args.swap_remove(i);
        }
    }

    /// The async closure at `at` is stored into site `site` through a wrapper: what it rejects with
    /// goes into the site of the promise type written in the site's type.
    /// Returns whether there is one.
    pub(crate) fn bind_async_fn(&mut self, at: Span, site: Span) -> bool {
        // Also in the body of an alias named there (`() => MaybePromise<T>`).
        let within = self.sites_within(site, 0);
        let promise = within.into_iter().find(|s| self.is_promise_site(*s));
        if let Some(s) = promise {
            self.fn_sites.closure_sites.insert(at, s);
        }
        promise.is_some()
    }

    /// Is the type written at site `s` a promise type?
    pub(super) fn is_promise_site(&self, s: Span) -> bool {
        self.is_site_of(s, |t| matches!(self.ty.kind(t), TyKind::Promise(..)))
    }

    /// Is a type that `is` says yes to written at site `s`?
    fn is_site_of(&self, s: Span, is: impl Fn(TyId) -> bool) -> bool {
        let ids = self.fn_sites.by_file.get(&s.file).into_iter().flatten();
        (ids.map(|&i| self.fn_sites.sites[i])).any(|(at, t)| at == s && is(t))
    }

    /// The site of a `Promise<T>` written within `range` that a value of `promise` may have:
    /// matched by shape, since the site's type may be generic (`() => T | Promise<T>`) or have
    /// another error type.
    pub(crate) fn promise_site_in(&self, range: Span, promise: TyId) -> Option<Span> {
        self.matching_sites(range, promise).next()
    }

    /// All of them.
    fn promise_sites_in(&self, range: Span, promise: TyId) -> Vec<Span> {
        self.matching_sites(range, promise).collect()
    }

    fn matching_sites(&self, range: Span, promise: TyId) -> impl Iterator<Item = Span> + '_ {
        let ids = self.fn_sites.by_file.get(&range.file).into_iter().flatten();
        (ids.map(|&i| self.fn_sites.sites[i]))
            .filter(move |(s, g)| {
                s.lo >= range.lo
                    && s.hi <= range.hi
                    && self.takes_rejections(*g)
                    && self.site_matches(*g, promise, 0)
            })
            .map(|(s, _)| s)
    }

    /// The site of the `Promise<T>` written as the type of the declaration named at `name`.
    pub(crate) fn written_promise_site(&self, name: Span, promise: TyId) -> Option<Span> {
        let range = *self.fn_sites.written.get(&name)?;
        self.promise_site_in(range, promise)
    }
}

impl Ctx<'_> {
    /// A function value of type `ty` (the closure created at `closure`, when it is one) is
    /// stored where the type written at `to` is expected: what its promises reject with that
    /// its type couldn't say (a closure's `return` into no site, a named async function's
    /// result) goes into the `Promise<T>` written there (`() => T | Promise<T>`).
    pub(crate) fn bind_stored_fn(&mut self, closure: Option<Span>, ty: TyId, to: Span) {
        let mut errs: Vec<TyId> = match closure {
            Some(at) => (self.fn_sites.closure_rejects.iter())
                .filter(|(c, _)| *c == at)
                .map(|(_, e)| *e)
                .collect(),
            None => vec![],
        };
        if let TyKind::FnPtr { ret, .. } = self.ty.kind(ty).clone() {
            if let Some(p) = self.promise_part(ret) {
                if let Some(e) = self.rejection_error(p) {
                    if e != self.ty.never {
                        errs.push(e);
                    }
                }
            }
        }
        if errs.is_empty() {
            return;
        }
        // A written method's site holds what its promises reject with (`method_site_ty`), not
        // the `Promise<T>` written in its declaration.
        if self.is_written_method_site(to) {
            for e in errs {
                if !self.reject_into_site_var(to, e) {
                    self.seed_site_with(to, e);
                }
            }
            return;
        }
        if let Some(site) = self.last_promise_site_in(to) {
            self.fn_sites.any_bound.extend(closure);
            for e in errs {
                if !self.reject_into_site_var(site, e) {
                    self.seed_site_with(site, e);
                }
            }
        }
    }

    /// The last site of a promise (or generator) type written within `range`, or in the body of an
    /// alias named there (`const make: Make = …`, `() => MaybePromise<T>`).
    fn last_promise_site_in(&self, range: Span) -> Option<Span> {
        let within = self.sites_within(range, 0);
        (within.into_iter().rev()).find(|s| self.is_site_of(*s, |t| self.takes_rejections(t)))
    }

    /// Where the type of the declaration named at `name` is written.
    pub(crate) fn written_range(&self, name: Span) -> Option<Span> {
        self.fn_sites.written.get(&name).copied()
    }
}
