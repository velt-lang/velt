//! Writes a view (`crate::view_refusal`) tests as they are made. `s.a = { n: 5 }` of an `s: { a: { n:
//! number } }` that views an object whose `a` is a class's instance can't be kept there, but only the
//! program's run tells whether `s` is such a view. Where the pair is one that would stop at its
//! conversion otherwise ([`Views::fills`](crate::object_view_demand::Views::fills)), it is a view all
//! the same: the write converts the value to the type of the object's field, as any write through a
//! view does, and is refused with a `TypeError` where it is no value of it (#6632), as one of an
//! object that is frozen. The function that makes it throws that error in the round that knows of
//! such writes (`Assumed::view_tests`), so that a `catch` around its call takes it, as it took the
//! error of the conversion.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::{Known, Uses, Write};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The pairs with such a write, and the field's name.
#[derive(Default)]
pub(super) struct Tested {
    /// The pair looked at may have such writes.
    pub on: bool,
    /// Those of the pair looked at.
    here: Vec<(TyId, TyId, String)>,
    /// Those of the accepted ones.
    pub found: Vec<(TyId, TyId, String)>,
    /// `Ctx::unseen_object_casts`, once asked.
    casts: Option<(Vec<(Span, TyId)>, FxHashSet<TyId>)>,
}

impl Tested {
    /// Is the write `w` to field `name` of a view of `pair`, which the object's field may not hold,
    /// tested as it is made? One of a value of the view's type, whose value is known there.
    pub(super) fn takes(&mut self, w: &Write, pair: (TyId, TyId), name: &str) -> bool {
        let tested = self.on && !w.delete && w.at.is_some();
        if tested && !self.here.iter().any(|t| (t.0, t.1) == pair && t.2 == name) {
            self.here.push((pair.0, pair.1, name.to_string()));
        }
        tested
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
            self.found.sort_unstable();
            self.found.dedup();
        }
    }
}

impl Ctx<'_> {
    /// Does the conversion of an object of type `from` to `to` stop where the program could tell its
    /// copy, unless it is a view (`Views::fills`)?
    pub(super) fn stops_otherwise(&self, from: TyId, to: TyId) -> bool {
        self.object_impls.views.fills.contains(&to) && self.may_be(from, to)
    }

    /// May the program see an object of type `from` again that it casts to `to`, and which has what
    /// `to` names? Such a cast is a view also where a write doesn't fit (#7243).
    pub(super) fn cast_seen(&mut self, from: TyId, to: TyId, known: &mut Known) -> bool {
        let casts = &self.object_impls.views.casts_from;
        let cast = |&(f, t): &(Option<TyId>, TyId)| t == to && f.is_none_or(|f| f == from);
        if !casts.iter().any(cast) || !self.view_object(to) {
            return false;
        }
        let fields = self.view_fields(to).unwrap_or_default();
        for (name, t, optional) in fields {
            if !optional && !self.has_field(from, &name) && !self.replaces_method(from, &name, t) {
                return false;
            }
        }
        let casts = &mut known.tested.casts;
        casts
            .get_or_insert_with(|| self.unseen_object_casts())
            .1
            .contains(&to)
    }

    /// The casts of an object that nothing else sees, to a type whose views test a write, stay
    /// copies: what they write is read back from them alone.
    pub(super) fn keep_unseen_copies(&mut self, tested: &Tested) {
        let Some((unseen, _)) = &tested.casts else {
            return;
        };
        let unseen: FxHashSet<Span> = (unseen.iter())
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

    /// May a field of type `t` hold a symbol: the value std asks with why a write is refused
    /// (std/lang/hooks/proxy_delete.velt `setRefused`)?
    pub(super) fn takes_symbol(&mut self, t: TyId) -> bool {
        let core = self.view_core(t);
        let members = self.union_members(core).unwrap_or_else(|| vec![core]);
        members.iter().any(|&m| *self.ty.kind(m) == TyKind::Symbol)
    }

    /// The writes that views test, each by its type as shown and its field's name: a type may have
    /// another number in the next round.
    pub(super) fn tested_writes(&self) -> Vec<String> {
        let tested = &self.object_impls.views.tested;
        let mut out: Vec<String> = (tested.iter())
            .map(|(_, t, name)| self.tested_key(*t, name))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The key of a write to field `name` of a value of type `t` (`Self::tested_writes`).
    pub(crate) fn tested_key(&self, t: TyId, name: &str) -> String {
        format!("{name} of {}", self.display(t))
    }
}
