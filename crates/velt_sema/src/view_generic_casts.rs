//! Views made by casts in generic code of typed values (`a as A & B` of an `a: A`, `v as Holder`
//! of a `v: T`, #4984). At an instantiation whose value's type lacks an optional member of the
//! target, such a cast without a view builds a new object (velt_vir `any_cast_lacks.rs`), where
//! TypeScript has one object. Each cast's pairs are what its instantiations give it
//! (`any_iface_sites::instantiated_casts`): the value's type and the target's, and only those are
//! checked as views (`crate::view_refusal`).
//!
//! A pair is asked for only where the program could tell the copy from the value
//! ([`Ctx::copy_told`]): it writes a field of an object of either type, or one through a type
//! parameter or an interface, or compares objects of either type by identity (also as a key of a
//! `Map`, a `Set` or a weak operation), or holds an object of either type as a dynamic value
//! other than by such a cast, which a write through `any` may reach and an identity test of
//! dynamic values (`objs.includes(r)` of an `objs: object[]`, `==`, a `switch`) may compare.
//! Elsewhere the copy is kept: a view's field access goes through the proxy, which a program
//! that only reads would pay for nothing.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::holders::{value_parts, Holders};
use crate::object_copies::{holds_by, Seen};

/// An object type held as `any`, as [`Ctx::given_pairs`] looks at it.
struct Given {
    from: TyId,
    /// The program writes a field of such an object, or of one within it.
    written: bool,
    /// It has code of its own ([`Ctx::runs_own_code`]).
    own_code: bool,
    /// It has each key written through an `any`. A plain object without one keeps what is written
    /// beside its fields, as a copy does; an instance of a class never does.
    keeps: bool,
}

impl Ctx<'_> {
    /// The pairs (value's type, target) of the generic casts of typed values the program could
    /// tell a copy at (module docs).
    pub(crate) fn generic_cast_views(&mut self) -> Vec<(TyId, TyId)> {
        if !self.object_impls.views.generic {
            return vec![];
        }
        let sites: FxHashSet<Span> = self.object_impls.views.casts.iter().copied().collect();
        let pairs = crate::any_iface_sites::instantiated_casts(self, &sites);
        let mut out = vec![];
        let mut reach = None;
        for (from, to) in pairs {
            let (from, to) = (self.core_of(from), self.core_of(to));
            if from == to || !self.view_object(to) || self.declared_by_std(to) {
                continue;
            }
            // Only a value lacking a member of the target is copied (velt_vir
            // `any_cast_lacks.rs`).
            if !self.lacks_member(from, to) {
                continue;
            }
            if self.copy_told(from, to) || self.held_as_dynamic(from, to, &mut reach) {
                out.push((from, to));
            }
        }
        out
    }

    /// Does object type `to` have a field object type `from` doesn't?
    fn lacks_member(&self, from: TyId, to: TyId) -> bool {
        match self.ty.kind(to) {
            TyKind::Adt(d, _) => (self.adt(*d))
                .is_some_and(|a| a.fields.iter().any(|f| !self.has_field(from, &f.name))),
            _ => false,
        }
    }

    /// May an object of type `from` or `to` be held as `any`, `unknown`, `object` or `Function`
    /// other than by these casts, where a write through `any` or an identity test of dynamic
    /// values (`===`, `==`, `includes`, a `switch`, a key) tells a copy from it? `reach`: the
    /// object types such values may hold, once asked.
    fn held_as_dynamic(&mut self, from: TyId, to: TyId, reach: &mut Option<Vec<TyId>>) -> bool {
        if reach.is_none() {
            let held = crate::any_iface_sites::held_outside_casts(self);
            let mut seen = FxHashSet::default();
            for x in held {
                holds_by(self, x, &mut |_: &mut Ctx, _: TyId| false, &mut seen);
            }
            let objects = seen.into_iter().map(|t| self.core_of(t));
            let mut objects: Vec<TyId> = objects
                .filter(|&t| matches!(self.ty.kind(t), TyKind::Adt(..)))
                .collect();
            objects.sort_unstable_by_key(|t| t.0);
            objects.dedup();
            *reach = Some(objects);
        }
        let objects = reach.clone().unwrap_or_default();
        objects.into_iter().any(|t| self.either(t, from, to))
    }

    /// Could the program tell a copy of an object of type `from` at type `to` from the object
    /// by a typed write or identity test (module docs)? One through `any` reaches only what is
    /// held as a dynamic value ([`Self::held_as_dynamic`]).
    fn copy_told(&mut self, from: TyId, to: TyId) -> bool {
        let writes = self.object_impls.views.writes.clone();
        for (at, name, _) in writes.into_iter().filter(|w| !w.2) {
            let told = match at {
                // Through a type parameter or an interface: whatever has the field.
                None => name.is_empty() || self.has_field(from, &name) || self.has_field(to, &name),
                // Of a generic function: at each type it is called with.
                Some(t) => {
                    self.either(t, from, to) || self.may_become(t, from) || self.may_become(t, to)
                }
            };
            if told {
                return true;
            }
        }
        let seen = self.object_copies.seen.clone();
        for (t, _, how) in seen {
            if !matches!(how, Seen::Identity | Seen::Key) {
                continue;
            }
            for m in self.compared_parts(t, &mut FxHashSet::default()) {
                if self.has_type_params(m) || self.either(m, from, to) {
                    return true;
                }
            }
        }
        false
    }

    /// The pairs of `sources` and the members of the unions the program casts dynamic values to
    /// (`Views::members`) whose copy it could tell from the object: by a write to either or to an
    /// object within, by a look at the member ([`Self::looked_at`]), or by code of the object's own
    /// ([`Self::runs_own_code`]). A program that only reads the fields of plain objects copies
    /// them, which costs less.
    pub(crate) fn member_pairs(&mut self, sources: &[TyId]) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        if views.members.is_empty() {
            return vec![];
        }
        let (members, looked) = (views.members.clone(), views.looked.clone());
        let writes: Vec<_> = (views.writes.iter())
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        let (mut own, mut written) = (Holders::default(), Holders::default());
        let mut told = |cx: &mut Ctx, x: TyId| {
            cx.runs_own_code(x, &mut own) || cx.holds_written(x, &writes, &mut written)
        };
        let mut out = vec![];
        for t in members {
            if self.declared_by_std(t) {
                continue;
            }
            let any = looked.contains(&t) || told(self, t);
            for &s in sources {
                if s != t && (any || told(self, s)) {
                    out.push((s, t));
                }
            }
        }
        out
    }

    /// The pairs of `sources` and the types dynamic values are given to without a cast
    /// (`Views::given`), as [`Self::member_pairs`], but for what a copy does and a view can't yet:
    /// none where the program deletes a key, or writes one the object lacks, through an `any` that
    /// may hold it (#5791). `held`: may a value of a type have become an `any`? The other types' places become places of a view (`Views::casts`).
    pub(crate) fn given_pairs(
        &mut self,
        sources: &[TyId],
        held: &mut dyn FnMut(&mut Self, TyId) -> bool,
    ) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        if views.given.is_empty() {
            return vec![];
        }
        let (sites, looked) = (views.given.clone(), views.looked.clone());
        let mut given: Vec<TyId> = sites.iter().map(|s| s.0).collect();
        given.sort_unstable();
        given.dedup();
        let (deletes, unknown_keys) = (views.deletes, views.unknown_keys);
        let writes: Vec<_> = (views.writes.iter())
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        // An element's index is no key of an object (`Views::unknown_keys`).
        let dynamic: Vec<String> = (views.added_keys.iter())
            .filter(|n| unknown_keys || !n.is_empty())
            .cloned()
            .collect();
        let (mut own, mut told) = (Holders::default(), Holders::default());
        let of: Vec<Given> = (sources.iter())
            .map(|&s| Given {
                from: s,
                written: self.holds_written(s, &writes, &mut told),
                own_code: self.runs_own_code(s, &mut own),
                keeps: self.class_of(s).is_some() || dynamic.iter().all(|n| self.holds_key(s, n)),
            })
            .collect();
        let mut out = vec![];
        for t in given {
            if self.declared_by_std(t) {
                continue;
            }
            // May the keys written through an `any` be the object's?
            let held = (deletes || !dynamic.is_empty()) && held(self, t);
            if held && (deletes || dynamic.iter().any(|n| n.is_empty())) {
                continue;
            }
            // A function is the same one in a copy, and what it writes is among the writes: it tells
            // no copy at a type that has functions itself, as an options object's.
            let functions = self.runs_own_code(t, &mut own);
            let looked = looked.contains(&t) || self.holds_written(t, &writes, &mut told);
            let before = out.len();
            for g in &of {
                let s = g.from;
                let own_code = || match functions {
                    true => self.class_of(s).is_some() || self.literal_struct(s),
                    false => g.own_code,
                };
                if s != t && (looked || g.written || own_code()) && (g.keeps || !held) {
                    out.push((s, t));
                }
            }
            if out.len() > before {
                let places = sites.iter().filter(|s| s.0 == t).map(|s| s.1);
                let places = places.filter(|&at| at != Span::DUMMY);
                self.object_impls.views.casts.extend(places);
            }
        }
        out
    }

    /// Has an object of type `t`, or one within it, a field `name`?
    fn holds_key(&mut self, t: TyId, name: &str) -> bool {
        let mut has = |cx: &mut Ctx, x: TyId| cx.has_field(x, name);
        holds_by(self, t, &mut has, &mut FxHashSet::default())
    }

    /// Has an object of type `t`, or one within it, code of its own: a class instance's methods and
    /// accessors, a literal's accessors, an interface's, a function in a field? What it writes through `this`, and
    /// what an accessor answers, a copy doesn't show. `own`: what is known of others.
    pub(crate) fn runs_own_code(&mut self, t: TyId, own: &mut Holders) -> bool {
        own.holds(self, t, &mut |cx, x| cx.has_own_code(x))
    }

    /// [`Self::runs_own_code`] of an object of type `x` itself.
    pub(crate) fn has_own_code(&self, x: TyId) -> bool {
        self.literal_struct(x)
            || self.class_of(x).is_some()
            || match self.ty.kind(x) {
                TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
                // An interface's value: a literal with accessors within another is one.
                TyKind::Dyn(..) => self.dynamic(x).is_none(),
                _ => false,
            }
    }

    /// Those of `types` that a value the program looks at may hold an object of: other than by
    /// reading its fields, in an identity test or a look at the whole object (`JSON.stringify`, a
    /// spread, a conversion to `any`), which has the fields its type lacks. `seen`: the looks
    /// (`object_copies::Copies::seen`).
    pub(crate) fn looked_at(
        &mut self,
        mut types: Vec<TyId>,
        seen: &[(TyId, Span, Seen)],
    ) -> Vec<TyId> {
        if types.is_empty() {
            return types;
        }
        // What the values hold, each type once.
        let mut held = FxHashSet::default();
        for (x, _, how) in seen {
            if matches!(how, Seen::FromDynamic) {
                continue;
            }
            if self.has_type_params(*x) {
                return types;
            }
            let mut work = vec![*x];
            while let Some(x) = work.pop() {
                if held.insert(x) {
                    work.extend(value_parts(self, x));
                }
            }
        }
        let cores: FxHashSet<TyId> = held.iter().map(|&x| self.core_of(x)).collect();
        types.retain(|&t| cores.contains(&t) || cores.iter().any(|&x| self.one_type(x, t)));
        types
    }

    /// Is `t` the type `from` or `to`, once lowered?
    fn either(&mut self, t: TyId, from: TyId, to: TyId) -> bool {
        let t = self.core_of(t);
        t == from || t == to || self.one_type(t, from) || self.one_type(t, to)
    }

    /// Does object type `t` have a field `name`?
    pub(crate) fn has_field(&self, t: TyId, name: &str) -> bool {
        match self.ty.kind(t) {
            TyKind::Adt(d, _) => {
                (self.adt(*d)).is_some_and(|a| a.fields.iter().any(|f| f.name == name))
            }
            _ => false,
        }
    }

    /// `t` out of its option.
    fn core_of(&self, t: TyId) -> TyId {
        self.ty.opt_payload(t).unwrap_or(t)
    }

    /// The types an identity test of a `t` compares: `t` out of its option, or its union's
    /// members.
    fn compared_parts(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> Vec<TyId> {
        if !seen.insert(t) {
            return vec![];
        }
        let parts = match self.ty.opt_payload(t) {
            Some(p) => vec![p],
            None => match self.union_members(t) {
                Some(members) => members,
                None => return vec![t],
            },
        };
        (parts.into_iter())
            .flat_map(|p| self.compared_parts(p, seen))
            .collect()
    }
}
