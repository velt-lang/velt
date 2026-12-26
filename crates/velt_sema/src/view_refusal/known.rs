//! What the look for views remembers about types ([`Known`]).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::TyId;
use crate::object_copies::holders::{Held, Holders};

use super::Uses;

/// What the pass found out about types, each looked at once however many pairs it is in.
pub(super) struct Known {
    /// The types whose values may hold a frozen one ([`Ctx::may_hold_frozen`]).
    pub(super) frozen: Holders,
    /// What a value that became an `any` (`Uses::to_any`) may be or hold.
    pub(super) dynamic: Held,
    /// The types whose objects a program could tell from a copy ([`Ctx::cast_told`]).
    pub(super) told: Holders,
    /// [`Ctx::view_sources`], once a field that holds anything asked for them: the list may take a
    /// walk over the whole program.
    pub(super) sources: Option<Vec<TyId>>,
    /// The arrays and tuples the program holds as `any` ([`Ctx::held_lists`]), once such a field
    /// asked for them.
    pub(super) lists: Option<Vec<TyId>>,
    pub(super) tested: super::tested::Tested,
    /// What the build says of writes: those that stop (view_refusal/stops.rs), and those that may be
    /// lost (view_refusal/lost.rs), by where they are.
    pub(super) warnings: Vec<(Span, Diagnostic)>,
    /// [`Ctx::view_fields`] of the types asked about: each is in as many pairs as the program casts
    /// to types.
    pub(super) fields: FxHashMap<TyId, Option<Rc<Fields>>>,
    /// The names of the fields the program writes of a value of each type cast to (empty: any).
    pub(super) written: FxHashMap<TyId, Rc<FxHashSet<String>>>,
    /// What [`Ctx::views_as`] found of a pair, with fields of wider types and with tested writes or
    /// not: an object type is within many others.
    pub(super) decided: FxHashMap<(TyId, TyId, bool, bool), bool>,
    /// The pairs within one that fits are to be listed, not only those that are new.
    pub(super) list_all: bool,
}

/// The fields of an object type as a view sees them: name, type, whether optional.
pub(super) type Fields = Vec<(String, TyId, bool)>;

impl Known {
    pub(super) fn warn(&mut self, at: Span, d: Diagnostic) {
        self.warnings.push((at, d));
    }

    pub(super) fn fields_of(&mut self, cx: &mut Ctx, t: TyId) -> Option<Rc<Fields>> {
        if let Some(f) = self.fields.get(&t) {
            return f.clone();
        }
        let f = cx.view_fields(t).map(Rc::new);
        self.fields.insert(t, f.clone());
        f
    }

    /// Does the program write one of the fields `names` of a value of type `to`?
    pub(super) fn writes_one(
        &mut self,
        cx: &mut Ctx,
        to: TyId,
        names: &[&str],
        uses: &Uses,
    ) -> bool {
        let written = match self.written.get(&to) {
            Some(names) => names.clone(),
            None => {
                let names = Rc::new(cx.written_names(to, uses));
                self.written.insert(to, names.clone());
                names
            }
        };
        written.contains("") && !names.is_empty() || names.iter().any(|&n| written.contains(n))
    }

    /// Are `a` and `b` one type (`Ctx::one_type`)? Not two with other fields, as most asked are.
    pub(super) fn one_type(&mut self, cx: &mut Ctx, a: TyId, b: TyId) -> bool {
        let fields = self.fields_of(cx, a).zip(self.fields_of(cx, b));
        let apart = fields.is_some_and(|(a, b)| {
            a.len() != b.len() || a.iter().zip(b.iter()).any(|(a, b)| a.0 != b.0)
        });
        !apart && cx.one_type(a, b)
    }
}
