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
//! **Tags.** A field of literals in the view's type (`kind: "a"`) whose object has another type there
//! (`string`, `"a" | "b"`) takes any value of that type through another name of the object: `o.kind = v`
//! of an `o: any`, of an `o: { kind: string }` or of a class's instance (#7010). Such a write goes on
//! as in Node. The field is noted with the tested ones all the same, as is a getter: where a union's
//! member is told by it, the value asks the object which member it is each time (velt_vir
//! `live_tags.rs`).

use super::{Fit, Write};
use crate::ctx::Ctx;
use crate::hir::{LitValue, TyId, TyKind};

/// The pairs with such a write, and the field's name.
#[derive(Default)]
pub(super) struct Tested {
    /// The pair looked at may have such writes.
    pub on: bool,
    /// Those of the pair looked at.
    here: Vec<(TyId, TyId, String)>,
    /// Those of the accepted ones.
    found: Vec<(TyId, TyId, String)>,
    /// Of the pair looked at, and of the accepted ones: is one a write of a value of the view's type?
    /// Any other is one through `any`, which tests its value by itself.
    typed_here: bool,
    pub typed: bool,
}

impl Tested {
    /// Is the write `w` to field `name` of a view of `pair`, which the object's field may not hold,
    /// tested as it is made? One of a value of the view's type, whose value is known there.
    pub(super) fn takes(&mut self, w: &Write, pair: (TyId, TyId), name: &str) -> bool {
        if self.on && !w.delete {
            // (One the scan of the bodies didn't read has no value: it goes through `any`.)
            self.typed_here |= w.value.is_some();
            self.note(pair, name);
        }
        self.on
    }

    /// Notes field `name` of a view of `pair`.
    pub(super) fn note(&mut self, pair: (TyId, TyId), name: &str) {
        if !self.here.iter().any(|t| (t.0, t.1) == pair && t.2 == name) {
            self.here.push((pair.0, pair.1, name.to_string()));
        }
    }

    /// [`Self::found`], each once and in order.
    pub(super) fn all(mut self) -> Vec<(TyId, TyId, String)> {
        self.found.sort_unstable();
        self.found.dedup();
        self.found
    }

    /// The pair is looked at: a view, or not.
    pub(super) fn end(&mut self, accepted: bool) {
        self.on = false;
        let here = std::mem::take(&mut self.here);
        let typed = std::mem::take(&mut self.typed_here);
        if accepted {
            self.typed |= typed;
            self.found.extend(here);
        }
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

    /// Must the program be checked again for the writes `tested`? A round before may not have told the
    /// functions that make one that it throws. With one error type every function may, and lowering
    /// sees the writes themselves (velt_vir can_throw/scan.rs `refused_write`): only std's hooks of a
    /// refused write must be there, which come with the first one known of a value of the view's type
    /// (`typed`).
    pub(super) fn tests_new(
        &self,
        typed: bool,
        tested: &[String],
        assumed: &crate::body::lazy_std::Assumed,
    ) -> bool {
        match self.ty.table.one_error.is_some() {
            true => typed && !tested.is_empty() && self.object_impls.views.tests.is_empty(),
            false => tested.iter().any(|t| !assumed.view_tests.contains(t)),
        }
    }

    /// The key of a write to field `name` of a value of type `t` (`Self::tested_writes`).
    pub(crate) fn tested_key(&self, t: TyId, name: &str) -> String {
        format!("{name} of {}", self.display(t))
    }
}
