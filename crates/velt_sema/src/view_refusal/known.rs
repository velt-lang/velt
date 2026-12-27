//! What the look for views remembers about types ([`Known`]).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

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
    pub(super) tested: super::tested::Tested,
    /// [`Ctx::view_fields`] of the types asked about: each is in as many pairs as the program casts
    /// to types.
    pub(super) fields: FxHashMap<TyId, Option<Rc<Fields>>>,
}

/// The fields of an object type as a view sees them: name, type, whether optional.
pub(super) type Fields = Vec<(String, TyId, bool)>;

impl Known {
    pub(super) fn fields_of(&mut self, cx: &mut Ctx, t: TyId) -> Option<Rc<Fields>> {
        if let Some(f) = self.fields.get(&t) {
            return f.clone();
        }
        let f = cx.view_fields(t).map(Rc::new);
        self.fields.insert(t, f.clone());
        f
    }
}
