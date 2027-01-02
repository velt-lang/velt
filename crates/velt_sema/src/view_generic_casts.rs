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

impl Ctx<'_> {
    /// `u as T` in `cast<T>`, `u as Box<T>`: the object types such a target becomes where its
    /// function is instantiated. A typed value's cast to an intersection (`a as A & B`) is paired
    /// with its target by its instantiations instead (`Ctx::generic_cast_views`).
    pub(crate) fn instantiated_view_targets(&mut self) -> Vec<TyId> {
        if !self.object_impls.views.generic
            || self.object_impls.sources.is_empty()
                && self.object_impls.views.classes.is_empty()
                && self.object_impls.views.ifaces.is_empty()
                && !self.holds_lists_as_any()
                && self.held_records().is_empty()
        {
            return vec![];
        }
        let mut keep = |cx: &mut Ctx, t: TyId| {
            let t = cx.present(t);
            let list = matches!(
                cx.ty.kind(t),
                TyKind::Param(_) | TyKind::Array(_) | TyKind::Tuple(_)
            );
            list || cx.is_object_type(t) || cx.record_type_args(t).is_some()
        };
        crate::check_work::add_generic_cast_walk();
        let out = crate::any_iface_sites::instantiated_targets(self, &mut keep);
        // (`cast<A | B>`: the object converted is one of a member.)
        let mut objects = vec![];
        for of in out {
            let t = self.present(of);
            for m in self.union_members(t).unwrap_or_else(|| vec![t]) {
                let m = self.present(m);
                if self.view_object(m) && !objects.contains(&m) {
                    self.note_new_target(of, m);
                    objects.push(m);
                }
                // (`cast<Row[]>`: the objects converted are its elements, as in `u as Row[]`.)
                for row in self.row_types(m) {
                    self.note_element_target(row);
                }
            }
        }
        objects
    }

    /// The types of the elements of `t` ([`Self::element_types`]), or of the unions they are.
    fn row_types(&mut self, t: TyId) -> Vec<TyId> {
        let mut rows = vec![];
        self.element_types(t, &mut rows);
        let members = |cx: &mut Self, r: TyId| cx.union_members(r).unwrap_or_else(|| vec![r]);
        rows.into_iter().flat_map(|r| members(self, r)).collect()
    }

    /// The types of the objects in the lists that generic code makes dynamic (`v as any` of a `v: S`
    /// that is a `Row[]`), where the program casts dynamic lists to others: its own code says only `S`.
    pub(crate) fn rows_held(&mut self) -> Vec<TyId> {
        let views = &self.object_impls.views;
        if !views.generic || views.elements.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        for t in crate::any_iface_sites::held_types(self) {
            for row in self.row_types(t) {
                let row = self.present(row);
                if self.is_object_type(row) || self.class_of(row).is_some() {
                    out.push(row);
                }
            }
        }
        out
    }

    /// The types of the elements of `t`, an array, a tuple or a record (or an optional one), and
    /// of those of its elements that are one themselves; none for another type.
    pub(crate) fn element_types(&self, t: TyId, out: &mut Vec<TyId>) {
        let core = |t: TyId| self.present(t);
        let mut work = vec![core(t)];
        // A type may hold itself (`interface Tree { [k: string]: Tree }`).
        let mut seen: Vec<TyId> = vec![];
        while let Some(t) = work.pop() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            match self.ty.kind(t) {
                TyKind::Array(e) => work.push(core(*e)),
                TyKind::Tuple(es) => work.extend(es.iter().map(|&e| core(e))),
                _ => match crate::body::lazy_std::record_args(self, t) {
                    Some((_, v)) => work.push(core(v)),
                    None if seen.len() > 1 => out.push(t),
                    None => {}
                },
            }
        }
    }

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
    /// `may`: which of them may be a view at a type.
    pub(crate) fn member_pairs(
        &mut self,
        sources: &[TyId],
        may: &mut dyn FnMut(&mut Self, TyId) -> Vec<usize>,
    ) -> Vec<(TyId, TyId)> {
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
            for s in may(self, t).into_iter().map(|i| sources[i]) {
                if s != t && (any || told(self, s)) {
                    out.push((s, t));
                }
            }
        }
        out
    }

    /// The pairs of `sources` and the types dynamic values are given to without a cast
    /// (`Views::given`), as [`Self::member_pairs`], but for what a copy does and a view can't yet:
    /// none at a type with functions in it no field of which is written (#6877), and none where the program deletes a key that the object always
    /// has, or writes one it lacks, through an `any` that may hold it (#5791). `may`: which of them may be a view at a
    /// type. `held`: may a value of a type have become an `any`? The other types' places become places of a view
    /// (`Views::casts`): `placed`, those types.
    pub(crate) fn given_pairs(
        &mut self,
        sources: &[TyId],
        may: &mut dyn FnMut(&mut Self, TyId) -> Vec<usize>,
        held: &mut dyn FnMut(&mut Self, TyId) -> bool,
        placed: &mut Vec<TyId>,
    ) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        if views.given.is_empty() {
            return vec![];
        }
        let looked = views.looked.clone();
        let mut given: Vec<TyId> = views.given.iter().map(|s| s.0).collect();
        given.sort_unstable();
        given.dedup();
        let unknown_keys = views.unknown_keys;
        let deletes = views.deletes;
        let writes: Vec<_> = (views.writes.iter())
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        // An element's index is no key of an object (`Views::unknown_keys`).
        let dynamic: Vec<String> = (views.added_keys.iter())
            .filter(|n| unknown_keys || !n.is_empty())
            .cloned()
            .collect();
        let (mut own, mut told) = (Holders::default(), Holders::default());
        let mut classes = Holders::default();
        // Of each object: could the program tell a copy of it, and has it each key written through
        // an `any`? A plain object without one keeps what is written beside its fields, as a copy
        // does; an instance of a class never does.
        // (Not of a record type of std's.)
        let mut lacking = rustc_hash::FxHashSet::default();
        let of: Vec<Option<(TyId, bool, bool)>> = (sources.iter())
            .map(|&s| {
                if self.declared_by_std(s) {
                    return None;
                }
                let tells =
                    self.runs_own_code(s, &mut own) || self.holds_written(s, &writes, &mut told);
                let has =
                    self.class_of(s).is_some() || dynamic.iter().all(|n| self.holds_key(s, n));
                if !has {
                    lacking.insert(s);
                }
                Some((s, tells, has || self.keeps_added(s)))
            })
            .collect();
        let mut out = vec![];
        for t in given {
            let written = self.holds_written(t, &writes, &mut told);
            // One with code of its own only where the program writes a field of it: a view of such an
            // object costs more than the copy, which nobody tells from it otherwise.
            // Nor one that holds an instance of a class of the program: the instance is read as itself
            // wherever it is, and a view of all that can be given there made counted arrays of a program's
            // lists (a type of options with a pair in it, under 50 sources).
            if self.declared_by_std(t)
                || self.runs_own_code(t, &mut own)
                    && (!written || self.holds_own_class(t, &mut classes))
            {
                continue;
            }
            // May the keys written through an `any` be the object's?
            let held = (deletes || !dynamic.is_empty()) && held(self, t);
            let looked = looked.contains(&t) || written;
            let taken = |of: &Option<(TyId, bool, bool)>| {
                let (s, tells, keeps) = (*of)?;
                (s != t && (looked || tells) && (keeps || !held)).then_some((s, t))
            };
            let first = out.len();
            out.extend(may(self, t).into_iter().filter_map(|i| taken(&of[i])));
            // (`view_refusal/walked.rs`.)
            let any = deletes || dynamic.iter().any(|n| n.is_empty());
            for &(s, t) in out[first..].iter().filter(|_| held) {
                if any || lacking.contains(&s) {
                    self.object_impls.views.newly.push((Some(s), t));
                }
            }
            // (Also where none of them may be a view: the place is one of a conversion all the same.)
            if of.iter().any(|of| taken(of).is_some()) {
                self.place_given(t);
                placed.push(t);
            }
        }
        out
    }

    /// The places where a dynamic value is given as `t` without a cast are places of a view.
    pub(crate) fn place_given(&mut self, t: TyId) {
        let views = &mut self.object_impls.views;
        let places = views.given.iter().filter(|s| s.0 == t).map(|s| s.1);
        (views.casts).extend(places.filter(|&at| at != Span::DUMMY));
    }

    /// Has an object of type `t`, or one within it, a field `name`?
    fn holds_key(&mut self, t: TyId, name: &str) -> bool {
        let mut has = |cx: &mut Ctx, x: TyId| cx.has_field(x, name);
        holds_by(self, t, &mut has, &mut FxHashSet::default())
    }

    /// Has an object of type `t`, or one within it, code of its own: a class instance's methods and
    /// accessors, a literal's accessors, an interface's, a function in a field? What it writes through `this`, and
    /// what an accessor answers, a copy doesn't show. `own`: what is known of others.
    fn runs_own_code(&mut self, t: TyId, own: &mut Holders) -> bool {
        own.holds(self, t, &mut |cx, x| cx.has_own_code(x))
    }

    /// Does an object of type `t`, or one within it, hold an instance of a class that std doesn't declare?
    fn holds_own_class(&mut self, t: TyId, classes: &mut Holders) -> bool {
        classes.holds(self, t, &mut |cx, x| {
            cx.class_of(x).is_some() && !cx.declared_by_std(x)
        })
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
        self.present(t)
    }

    /// The types an identity test of a `t` compares: `t` out of its option, or its union's
    /// members.
    pub(crate) fn compared_parts(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> Vec<TyId> {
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
