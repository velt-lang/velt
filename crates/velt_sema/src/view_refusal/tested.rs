//! Writes a view (`crate::view_refusal`) tests as they are made. `s.a = { n: 5 }` of an `s: { a: { n:
//! number } }` that views an object whose `a` is a class's instance can't be kept there, but only the
//! program's run tells whether `s` is such a view. Where the pair is one that would stop at its
//! conversion otherwise ([`Views::fills`](crate::object_view_demand::Views::fills)), it is a view all
//! the same: the write converts the value to the type of the object's field, as any write through a
//! view does, and is refused with a `TypeError` where it is no value of it (#6632), as one of an
//! object that is frozen. The function that makes it throws that error in the round that knows of
//! such writes (`Assumed::view_tests`), so that a `catch` around its call takes it, as it took the
//! error of the conversion.

use super::Write;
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

    /// The object's field `name` holds anything in the next round (view_refusal/open_fields.rs).
    pub(super) fn leave(&mut self, pair: (TyId, TyId), name: &str) {
        self.here.retain(|t| (t.0, t.1) != pair || t.2 != name);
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
