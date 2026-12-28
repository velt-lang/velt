//! Writes a view (`crate::view_refusal`) tests as they are made. `s.a = { n: 5 }` of an `s: { a: { n:
//! number } }` that views an object whose `a` is a class's instance can't be kept there, but only the
//! program's run tells whether `s` is such a view. Where the pair is one that would stop at its
//! conversion otherwise ([`Views::fills`](crate::object_view_demand::Views::fills)), it is a view all
//! the same: the write converts the value to the type of the object's field, as any write through a
//! view does, and is refused with a `TypeError` where it is no value of it (#6632), as one of an
//! object that is frozen. The function that makes it throws that error in the round that knows of
//! such writes (`Assumed::view_tests`), so that a `catch` around its call takes it, as it took the
//! error of the conversion.
//!
//! So is a cast of an object that the program may see again (#7243): a copy would lose every write,
//! those that fit too. One of an object nothing else sees stays a copy, which takes any write
//! ([`Ctx::casts_unseen`]). A write that would replace a method of a class's instance is
//! refused whatever it stores, as no instance holds a method of its own (#7283).
//!
//! **Tags.** A field of literals in the view's type (`kind: "a"`) whose object has another type there
//! (`string`, `"a" | "b"`) takes any value of that type through another name of the object: `o.kind = v`
//! of an `o: any`, of an `o: { kind: string }` or of a class's instance (#7010). Such a write goes on
//! as in Node. The field is noted with the tested ones all the same, as is a getter: where a union's
//! member is told by it, the value asks the object which member it is each time (velt_vir
//! `live_tags.rs`).
//!
//! **Wider fields.** The other way round, a field of the object's of literals that the view's type
//! has as a `string`, a `number` or a `boolean` takes the values of the view's that are its own; any
//! other is refused as it is written (#7508).

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{Fit, Known, Uses, Write};
use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId, TyKind};
use crate::record_cast_views::UnseenCasts;

/// The pairs with such a write, and the field's name.
#[derive(Default)]
pub(super) struct Tested {
    /// The pair looked at may have such writes.
    pub on: bool,
    /// Those of the pair looked at.
    here: Vec<(TyId, TyId, String)>,
    /// Those of the accepted ones.
    found: Vec<(TyId, TyId, String)>,
    /// What was asked of the casts (`Ctx::casts_unseen`), and the casts that stay copies.
    pub(super) casts: UnseenCasts,
    copies: Vec<(Span, TyId)>,
}

impl Tested {
    /// Is the write `w` to field `name` of a view of `pair`, which the object's field may not hold,
    /// tested as it is made? One of a value of the view's type, whose value is known there.
    pub(super) fn takes(&mut self, w: &Write, pair: (TyId, TyId), name: &str) -> bool {
        let tested = self.on && !w.delete && w.at.is_some();
        if tested {
            self.note(pair, name);
        }
        tested
    }

    /// Notes field `name` of a view of `pair`.
    pub(super) fn note(&mut self, pair: (TyId, TyId), name: &str) {
        if !self.here.iter().any(|t| (t.0, t.1) == pair && t.2 == name) {
            self.here.push((pair.0, pair.1, name.to_string()));
        }
    }

    /// Does the program write a value to the field `name` of a view of `pair`, where the object has
    /// a method? No instance holds a method of its own, so the write is refused (#7283).
    pub(super) fn method(&mut self, uses: &Uses, pair: (TyId, TyId), name: &str) -> bool {
        let mut writes = uses.writes.iter();
        let write = writes.find(|w| w.at == Some(pair.1) && w.name == name && !w.delete);
        write.is_some_and(|w| self.takes(w, pair, name))
    }

    /// The pair is looked at: a view, or not.
    pub(super) fn end(&mut self, accepted: bool) {
        self.on = false;
        let here = std::mem::take(&mut self.here);
        if accepted {
            self.found.extend(here);
        }
    }
}

impl Tested {
    /// The writes of the accepted pairs, once all are looked at.
    pub(super) fn all(mut self) -> Vec<(TyId, TyId, String)> {
        self.found.sort_unstable();
        self.found.dedup();
        self.found
    }
}

impl Ctx<'_> {
    /// Does the conversion of an object of type `from` to `to` stop where the program could tell its
    /// copy, unless it is a view (`Views::fills`)?
    pub(super) fn stops_otherwise(&self, from: TyId, to: TyId) -> bool {
        self.object_impls.views.fills.contains(&to) && self.may_be(from, to)
    }

    /// Is field `name` of `to` of literals of the object's type `have` for it, which it fits as `fit`?
    pub(super) fn literal_of(&mut self, to: TyId, name: &str, (have, fit): (TyId, &Fit)) -> bool {
        if !matches!(fit, Fit::Checked(None)) {
            return false;
        }
        let fields = self.view_fields(to).unwrap_or_default();
        let Some(&(_, want, _)) = fields.iter().find(|f| f.0 == name) else {
            return false;
        };
        self.holds_literals(have, want)
    }

    /// Is field `name` of `to` of the type whose literals the object's own field, of type `have`, is
    /// of (a `string` of an `"a" | "b"`)?
    pub(super) fn literals_seen_wider(
        &mut self,
        to: TyId,
        name: &str,
        (have, fit): (TyId, &Fit),
    ) -> bool {
        if !matches!(fit, Fit::Wide(_)) {
            return false;
        }
        let fields = self.view_fields(to).unwrap_or_default();
        let want = fields.iter().find(|f| f.0 == name).map(|f| f.1);
        let Some(want) = want else { return false };
        let (h, w) = (self.view_core(have), self.view_core(want));
        // Also one of a `string | number`.
        let of = self.union_members(w).unwrap_or_else(|| vec![w]);
        of.into_iter().any(|w| self.holds_literals_of(w, h))
    }

    /// Is field `name` of `to` of literals of what a getter of the object's type returns (`have`)? It
    /// may return another each time, whatever the program writes.
    pub(super) fn computed_tag(
        &mut self,
        from: TyId,
        to: TyId,
        (name, have): (&str, TyId),
    ) -> bool {
        if !self.has_getter(from, name) {
            return false;
        }
        let fields = self.view_fields(to).unwrap_or_default();
        let want = fields.iter().find(|f| f.0 == name).map(|f| f.1);
        want.is_some_and(|w| self.holds_literals(have, w))
    }

    fn holds_literals(&mut self, have: TyId, want: TyId) -> bool {
        let (h, w) = (self.view_core(have), self.view_core(want));
        self.holds_literals_of(h, w)
    }

    /// May the program see an object of type `from` again that it casts to `to`, and which has what
    /// `to` names? Such a cast is a view also where a write doesn't fit (#7243).
    pub(super) fn cast_seen(
        &mut self,
        (from, to): (TyId, TyId),
        uses: &Uses,
        known: &mut Known,
    ) -> bool {
        let casts = &self.object_impls.views.casts_from;
        let cast = |&(f, t): &(Option<TyId>, TyId)| t == to && f.is_none_or(|f| f == from);
        if !casts.iter().any(cast) || !self.view_object(to) {
            return false;
        }
        let fields = self.view_fields(to).unwrap_or_default();
        for (name, t, optional) in fields {
            let has = optional || self.has_field(from, &name) || self.has_getter(from, &name);
            if !has && !self.replaces_method(from, &name, t) {
                return false;
            }
        }
        let found = self.casts_unseen(to, &uses.by_name(), &mut known.tested.casts);
        let copies = found.unseen.into_iter().map(|at| (at, to));
        known.tested.copies.extend(copies);
        found.seen
    }

    /// The pairs of an object's type (of `sources`) and one that dynamic values are converted to (`casts`,
    /// and those given, a union's members and elements), that are no view of `found` and whose copy
    /// would lose a write: the program writes to an object of one of the two, or to one within, and may
    /// look at the other after.
    pub(super) fn lost_copies(
        &mut self,
        (casts, sources): (&[TyId], &[TyId]),
        found: &FxHashSet<(TyId, TyId)>,
        (uses, known): (&Uses, &mut Known),
    ) -> Vec<(TyId, TyId)> {
        let views = &self.object_impls.views;
        // (An element's index, `o.list[i] = v`, is no key of an object.)
        let keys = views.unknown_keys;
        let writes: Vec<_> = (uses.by_name().into_iter())
            .filter(|w| keys || w.0.is_some() || !w.1.is_empty())
            .collect();
        if writes.is_empty() {
            return vec![];
        }
        let mut to: Vec<TyId> = casts.to_vec();
        to.extend(views.given.iter().map(|g| g.0));
        to.extend(views.members.iter().chain(&views.elements));
        to.sort_unstable();
        to.dedup();
        let mut out = vec![];
        for t in to {
            let t = self.view_core(t);
            if !self.view_object(t) || self.declared_by_std(t) {
                continue;
            }
            for &s in sources {
                let s = self.view_core(s);
                let object = self.view_object(s) || self.view_class(s);
                if object
                    && !found.contains(&(s, t))
                    && self.may_be(s, t)
                    && self.shares_field(s, t)
                    && !self.one_type(s, t)
                    && self.copy_written((s, t), &writes, 0)
                    && self.copy_seen((s, t), &writes, known)
                {
                    out.push((s, t));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Does the program write to a field of an object of one of the two types, or of an object in a field
    /// of it that would be copied with it? What is in an array, a tuple, a map or a record is seen
    /// through a view of that one.
    fn copy_written(
        &mut self,
        (from, to): (TyId, TyId),
        writes: &[(Option<TyId>, String)],
        depth: u32,
    ) -> bool {
        if (writes.iter()).any(|(at, name)| {
            self.written_at(from, *at, name) || self.written_at(to, *at, name)
        }) {
            return true;
        }
        let (Some(have), Some(want)) = (self.view_fields(from), self.view_fields(to)) else {
            return true;
        };
        for (name, w, _) in want {
            let Some(&(_, h, _)) = have.iter().find(|h| h.0 == name) else {
                continue;
            };
            let (h, w) = (self.view_core(h), self.view_core(w));
            let copied = self.view_object(h) && self.view_object(w) && !self.one_type(h, w);
            if copied && (depth > 4 || self.copy_written((h, w), writes, depth + 1)) {
                return true;
            }
        }
        false
    }

    /// May the program look at an object of type `from` again after its conversion to `to`?
    fn copy_seen(
        &mut self,
        (from, to): (TyId, TyId),
        writes: &[(Option<TyId>, String)],
        known: &mut Known,
    ) -> bool {
        let casts = &self.object_impls.views.casts_from;
        let cast = |&(f, t): &(Option<TyId>, TyId)| t == to && f.is_none_or(|f| f == from);
        !casts.iter().any(cast) || self.casts_unseen(to, writes, &mut known.tested.casts).seen
    }

    /// The casts of an object that nothing else sees, to a type whose views test a write, stay
    /// copies: what they write is read back from them alone.
    pub(super) fn keep_unseen_copies(&mut self, tested: &Tested) {
        let unseen: FxHashSet<Span> = (tested.copies.iter())
            .filter(|(_, t)| tested.found.iter().any(|f| f.1 == *t))
            .map(|c| c.0)
            .collect();
        let casts = &mut self.object_impls.views.casts;
        casts.retain(|at| !unseen.contains(at));
    }

    /// Has class `from` a method `name`, where a view has a field of function type `t`?
    pub(super) fn replaces_method(&mut self, from: TyId, name: &str, t: TyId) -> bool {
        matches!(self.ty.kind(self.view_core(t)), TyKind::FnPtr { .. })
            && self.view_class(from)
            && (self.class_members(from).iter())
                .any(|m| m.0 == name && m.1.is_none() && m.2.is_none())
    }

    /// Is a value of type `value` one an object's field of type `have` holds as it is?
    pub(super) fn takes_write(&mut self, have: TyId, value: TyId) -> bool {
        if self.one_type(have, value) || self.dynamic(have).is_some() {
            return true;
        }
        let (h, v) = (self.view_core(have), self.view_core(value));
        // An optional field takes what its type without `undefined` does.
        if h != have && v == value && self.undefined_option(have) && self.one_type(h, value) {
            return true;
        }
        let nothing = v == value || self.ty.nothing_of(have) == self.ty.nothing_of(value);
        nothing && self.holds_literals_of(h, v)
    }

    /// Is `t` a literal type, or a union of them, whose values all are of the type `of`: a primitive
    /// one, or a union of literals with each of them (`"a"` of an `"a" | "b"`)?
    pub(crate) fn holds_literals_of(&mut self, of: TyId, t: TyId) -> bool {
        if let Some(members) = self.union_members(t) {
            return members.into_iter().all(|m| self.holds_literals_of(of, m));
        }
        let literal = matches!(self.ty.kind(t), TyKind::Literal(_));
        if let Some(own) = self.union_members(of).filter(|_| literal) {
            let literals = own
                .iter()
                .all(|&m| matches!(self.ty.kind(m), TyKind::Literal(_)));
            return literals && own.into_iter().any(|m| self.one_type(m, t));
        }
        matches!(
            (self.ty.kind(of), self.ty.kind(t)),
            (TyKind::Str, TyKind::Literal(LitValue::Str(_)))
                | (TyKind::Bool, TyKind::Literal(LitValue::Bool(_)))
                | (
                    TyKind::Float(_) | TyKind::Int(_),
                    TyKind::Literal(LitValue::Int(..) | LitValue::Float(..))
                )
        )
    }

    /// May a field of type `t` hold a symbol: the value std asks with why a write is refused
    /// (std/lang/hooks/proxy_delete.velt `setRefused`)?
    pub(super) fn takes_symbol(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        let members = self.union_members(core).unwrap_or_else(|| vec![core]);
        members.iter().any(|&m| *self.ty.kind(m) == TyKind::Symbol)
    }

    /// The writes that views test, each by its type as shown and its field's name: a type may have
    /// another number in the next round. None of a tag, which takes any.
    pub(super) fn tested_writes(&mut self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for (s, t, name) in self.object_impls.views.tested.clone() {
            let field = |cx: &mut Self, t: TyId| {
                let fields = cx.view_fields(t).unwrap_or_default();
                fields.iter().find(|f| f.0 == name).map(|f| f.1)
            };
            let (have, want) = (field(self, s), field(self, t));
            if have
                .zip(want)
                .is_some_and(|(h, w)| self.holds_literals(h, w))
            {
                continue;
            }
            out.push(self.tested_key(t, &name));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The key of a write to field `name` of a value of type `t` (`Self::tested_writes`).
    pub(crate) fn tested_key(&self, t: TyId, name: &str) -> String {
        format!("{name} of {}", self.display(t))
    }
}
