//! What the look for views remembers about types ([`Known`]).

use std::rc::Rc;

use rustc_hash::FxHashMap;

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
    pub(super) tested: super::tested::Tested,
    /// The fields that would have to hold anything for the pair looked at to fit
    /// (view_refusal/open_fields.rs).
    pub(super) opens: Vec<(TyId, String)>,
    /// The program's reads, once asked for (view_refusal/lost_writes.rs).
    pub(super) reads: Option<super::lost_writes::Reads>,
    /// A value the object's field may not hold is written through the pair looked at, and the
    /// fields written through an `any` that may be such a view.
    pub(super) misfit: bool,
    pub(super) dynamic_writes: Vec<(TyId, String)>,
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
