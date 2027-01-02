//! What the look for views remembers about types ([`Known`]).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::elsewhere::Elsewhere;
use super::tested::Tested;
use super::walked::Walked;
use super::Uses;
use crate::ctx::Ctx;
use crate::hir::TyId;
use crate::object_copies::holders::{Held, Holders};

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
    /// The records the program holds as `any` ([`Ctx::held_records`]), once one asked.
    pub(super) records: Option<Vec<TyId>>,
    /// What [`Uses::placed`](super::Uses) has, and the types a record of `any` may hold of it, once
    /// one asked.
    pub(super) placed: Vec<TyId>,
    pub(super) placed_in: Option<Vec<TyId>>,
    /// The object types a record of `any` is a view at, and the pairs of what else it may hold and
    /// those types ([`Ctx::within_records`]).
    pub(super) parts: FxHashSet<TyId>,
    /// What the fields of the types records are cast to may hold ([`Ctx::held_below`]).
    pub(super) below: FxHashSet<TyId>,
    pub(super) within: Vec<(TyId, TyId)>,
    pub(super) tested: Tested,
    pub(super) walked: Walked,
    /// The pairs found to be no view ([`Ctx::views_as`]), each with whether it may have fields of
    /// wider types and writes that are tested as they are made.
    pub(super) unfit: FxHashSet<(TyId, TyId, bool, bool)>,
    /// [`Ctx::wide_fit`] of a field that holds anything: the types it has and is seen at.
    pub(super) held_parts: FxHashMap<(TyId, TyId), Option<Pairs>>,
    /// The pairs it took to fit, in order, for a part that turns out to be no view.
    pub(super) taken: Vec<(TyId, TyId)>,
    /// [`Ctx::view_fields`] of the types asked about: each is in as many pairs as the program casts
    /// to types.
    pub(super) fields: FxHashMap<TyId, Option<Rc<Fields>>>,
    /// Whether the program writes a field of a type ([`Known::written`]), by its name.
    written: FxHashMap<TyId, FxHashMap<String, bool>>,
    /// What the program's casts add to its objects ([`Known::added`]).
    pub(super) elsewhere: Elsewhere,
    /// The object types that a view gives what an object holds as `any` ([`Ctx::held_as_any`]).
    pub(super) held_as_any: FxHashSet<TyId>,
}

/// Pairs of an object's type and a view's.
pub(super) type Pairs = Vec<(TyId, TyId)>;

/// The fields of an object type as a view sees them: name, type, whether optional.
pub(super) type Fields = Vec<(String, TyId, bool)>;

impl Known {
    /// Nothing is known but which types became an `any` (`Uses::to_any`).
    pub(super) fn of(uses: &Uses) -> Known {
        Known {
            frozen: Holders::default(),
            dynamic: Held::of(&uses.to_any),
            told: Holders::default(),
            sources: None,
            lists: None,
            records: None,
            placed: uses.placed.clone(),
            placed_in: None,
            parts: FxHashSet::default(),
            below: FxHashSet::default(),
            within: vec![],
            tested: Tested::default(),
            walked: Walked::default(),
            unfit: FxHashSet::default(),
            taken: vec![],
            held_parts: FxHashMap::default(),
            fields: FxHashMap::default(),
            written: FxHashMap::default(),
            elsewhere: Elsewhere::default(),
            held_as_any: FxHashSet::default(),
        }
    }

    /// Does the program write one of the fields `names` of a value of object type `t`
    /// ([`Ctx::writes_one`])?
    pub(super) fn written(&mut self, cx: &mut Ctx, t: TyId, names: &[&str], uses: &Uses) -> bool {
        let known = self.written.entry(t).or_default();
        names.iter().any(|&n| match known.get(n) {
            Some(&written) => written,
            None => {
                let written = cx.writes_one(t, &[n], uses, false);
                known.insert(n.to_string(), written);
                written
            }
        })
    }

    pub(super) fn fields_of(&mut self, cx: &mut Ctx, t: TyId) -> Option<Rc<Fields>> {
        if let Some(f) = self.fields.get(&t) {
            return f.clone();
        }
        let f = cx.view_fields(t).map(Rc::new);
        self.fields.insert(t, f.clone());
        f
    }
}
