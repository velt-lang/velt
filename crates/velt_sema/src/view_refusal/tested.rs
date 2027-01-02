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
    /// The types of the objects of `found` with the field that a write names which doesn't fit.
    unfit: Vec<(TyId, String)>,
    unfit_here: Vec<(TyId, String)>,
    /// The types of the views through which a `delete` of a field that the object can't lose stops.
    /// Also of a pair that is no view in the end: it only lets casts whose object nothing else sees stay
    /// copies, which is right for any type.
    deleted: FxHashSet<TyId>,
    /// The fields of literals that tell the members of a union.
    tags: FxHashSet<String>,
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

    /// Does a `delete` through a view at `to` of a field that its object can't lose stop there? Else
    /// the pair is no view.
    pub(super) fn stops_delete(&mut self, to: TyId) -> bool {
        if self.on {
            self.deleted.insert(to);
        }
        self.on
    }

    /// The write that [`Self::takes`] takes is of a value the object, of type `from`, can't hold.
    pub(super) fn unfit(&mut self, from: TyId, name: &str) {
        self.unfit_here.push((from, name.to_string()));
    }

    /// The same of an object of an accepted pair.
    pub(super) fn unfit_found(&mut self, from: TyId, name: &str) {
        self.unfit.push((from, name.to_string()));
    }

    /// Notes the tag `name` of a view of `pair`.
    pub(super) fn tag(&mut self, pair: (TyId, TyId), name: &str) {
        self.tags.insert(name.to_string());
        self.note(pair, name);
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

    /// How much is noted of the pair looked at, for [`Self::forget`].
    pub(super) fn noted(&self) -> (usize, usize) {
        (self.here.len(), self.unfit_here.len())
    }

    /// Forgets what was noted since: of a part that is no view.
    pub(super) fn forget(&mut self, (here, unfit): (usize, usize)) {
        self.here.truncate(here);
        self.unfit_here.truncate(unfit);
    }

    /// The pair is looked at: a view, or not.
    pub(super) fn end(&mut self, accepted: bool) {
        self.on = false;
        let (here, unfit) = (
            std::mem::take(&mut self.here),
            std::mem::take(&mut self.unfit_here),
        );
        if accepted {
            self.found.extend(here);
            self.unfit.extend(unfit);
        }
    }
}

impl Tested {
    /// The names of the fields of accepted pairs that a write names which the object can't hold: one that a
    /// literal makes as an `any`, which is given room for it. Not a union's tag, by whose literals its
    /// members are told.
    pub(super) fn unfit_names(&self, cx: &Ctx) -> Vec<String> {
        let mut out = vec![];
        for (from, name) in &self.unfit {
            if cx.given_room(*from) && !self.tags.contains(name) && !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }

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

    /// Is an object of type `from`, held as `any` in generic code alone (`ObjectImpls::generic_only`), copied by a
    /// cast to `to`, which is made of the object's members (`Ctx::filled_by_members`, `Views::fills`)? A cast to
    /// any other type would stop, so there it is seen as that type. So it is where the program writes a field
    /// of `to`: the copy alone would have what is written.
    pub(super) fn copied_as_before(&mut self, from: TyId, to: TyId, uses: &Uses) -> bool {
        if !self.object_impls.generic_only.contains(&from) {
            return false;
        }
        let fills = self.object_impls.views.fills.contains(&to) || self.filled_by_members(to);
        if fills && self.view_object(to) {
            let fields = self.view_fields(to).unwrap_or_default();
            let names: Vec<&str> = fields.iter().map(|f| f.0.as_str()).collect();
            if self.writes_one(to, &names, uses, false) {
                return false;
            }
        }
        fills || !self.may_be(from, to)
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
        self.may_hold_literals(have, want)
    }

    /// Is an object of type `from` one that a literal makes as an `any`, whose fields are given room for
    /// what the program writes to them ([`Tested::unfit_names`])?
    pub(super) fn given_room(&self, from: TyId) -> bool {
        self.object_impls.views.made.contains(&from) && !self.literal_struct(from)
    }

    /// Is field `name` of `to` of [`Self::some_literals`] of the object's?
    pub(super) fn some_literals_of(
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
        want.is_some_and(|w| self.some_literals(have, w))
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
        want.is_some_and(|w| self.may_hold_literals(have, w))
    }

    /// Are the literals `want` ones of the type `have`: of a `string`, of a union with one
    /// (`string | number`), or of an `any`, which holds anything (#7892)?
    pub(super) fn may_hold_literals(&mut self, have: TyId, want: TyId) -> bool {
        let (h, w) = (self.view_core(have), self.view_core(want));
        if self.dynamic(h).is_some() {
            return self.are_literals(w);
        }
        let of = self.union_members(h).unwrap_or_else(|| vec![h]);
        self.holds_literals_of(h, w) || of.into_iter().any(|h| self.holds_literals_of(h, w))
    }

    /// `hir::ObjectViews::proxied_tags` of the program.
    pub(crate) fn proxied_tags(&mut self) -> Vec<(TyId, String)> {
        let views = &self.object_impls.views;
        let mut to = views.members.clone();
        to.extend(views.given.iter().map(|g| g.0));
        if to.is_empty() || !self.program_constructs_proxies() {
            return vec![];
        }
        to.sort_unstable();
        to.dedup();
        let mut out = vec![];
        for t in to {
            for (name, of, _) in self.view_fields(t).unwrap_or_default() {
                let core = self.view_core(of);
                if self.are_literals(core) {
                    out.push((t, name));
                }
            }
        }
        out
    }

    /// Is `t` a literal type, or a union of them?
    fn are_literals(&mut self, t: TyId) -> bool {
        let of = self.union_members(t).unwrap_or_else(|| vec![t]);
        of.into_iter()
            .all(|t| matches!(self.ty.kind(t), TyKind::Literal(_)))
    }

    /// May the program see an object of type `from` again that it casts to `to`, and which has what
    /// `to` names? Such a cast is a view also where a write doesn't fit (#7243).
    pub(super) fn cast_seen(
        &mut self,
        (from, to): (TyId, TyId),
        uses: &Uses,
        known: &mut Known,
    ) -> bool {
        let views = &self.object_impls.views;
        let cast = |&(f, t): &(Option<TyId>, TyId)| t == to && f.is_none_or(|f| f == from);
        // (`const v: T = s` is one of an object given without a cast.)
        let given = |g: &(TyId, Span)| g.0 == to && g.1 != Span::DUMMY;
        let named = views.casts_from.iter().any(cast);
        let cast = named || views.given.iter().any(given);
        // What an array, a tuple or a record holds is seen there again; so may what a type parameter's
        // cast converts be, or a call through an `any` (`Views::given` at no place).
        let held = views.elements.contains(&to)
            || !cast && (views.generic || views.given.iter().any(|g| g.0 == to));
        if !(cast || held) || !self.view_object(to) {
            return false;
        }
        let fields = self.view_fields(to).unwrap_or_default();
        for (name, t, optional) in fields {
            let has = optional || self.has_field(from, &name) || self.has_getter(from, &name);
            if !has && !self.replaces_method(from, &name, t) {
                return false;
            }
        }
        known.walked.tests = !named;
        if !cast {
            return true;
        }
        let found = self.casts_unseen(to, &uses.by_name(), &mut known.tested.casts);
        let copies = found.unseen.into_iter().map(|at| (at, to));
        known.tested.copies.extend(copies);
        found.seen
    }

    /// The casts of an object that nothing else sees, to a type whose views test a write or stop a
    /// `delete`, stay copies: what they write is read back from them alone. Those types.
    pub(super) fn keep_unseen_copies(&mut self, tested: &Tested) -> Vec<TyId> {
        let unseen: Vec<(Span, TyId)> = (tested.copies.iter().copied())
            .filter(|(_, t)| tested.deleted.contains(t) || tested.found.iter().any(|f| f.1 == *t))
            .collect();
        let at: FxHashSet<Span> = unseen.iter().map(|c| c.0).collect();
        let casts = &mut self.object_impls.views.casts;
        casts.retain(|c| !at.contains(c));
        let mut of: Vec<TyId> = unseen.into_iter().map(|c| c.1).collect();
        of.sort_unstable();
        of.dedup();
        of
    }

    /// Has class `from` a method `name`, where a view has a field of function type `t`?
    pub(super) fn replaces_method(&mut self, from: TyId, name: &str, t: TyId) -> bool {
        matches!(self.ty.kind(self.view_core(t)), TyKind::FnPtr { .. })
            && self.object_class(from)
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
        nothing && (self.may_hold_literals(h, v) || self.holds_number(h, v))
    }

    /// Is `of` the type `number`, and each value of `t`, a number of a size, one it holds exactly?
    fn holds_number(&self, of: TyId, t: TyId) -> bool {
        use crate::hir::IntTy::*;
        of == self.ty.f64
            && match self.ty.kind(t) {
                TyKind::Float(_) => true,
                TyKind::Int(i) => matches!(i, I8 | I16 | I32 | U8 | U16 | U32),
                _ => false,
            }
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
    /// another number in the next round. None of a tag, which takes any. One of a field that the next
    /// round gives room for anything is among them: an object of std's, or of a class, gets none.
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
                .is_some_and(|(h, w)| self.may_hold_literals(h, w))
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
