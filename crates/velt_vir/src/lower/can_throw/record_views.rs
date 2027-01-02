//! std's operations on a record that is a view of an object (std/prelude/record.velt `[RECORD_GET]`,
//! `[RECORD_SET]`, `[RECORD_DELETE]`): a read, of one key or of the whole (`recordViewSync`), may run an
//! accessor of the object or find what is of another type, a write or a `delete` may be refused. A record of a type no view has (`Cx::record_view`) has no such code, so what throws
//! goes by the same types, for each instance of a generic function by its own.

use velt_sema::hir::{Def, DefId, Intrinsic, Mentions, Program, TyId, TyKind, TyTable};

use super::{Source, Viewed};
use crate::lower::Cx;

/// The type of the values of the record type `t`.
pub(super) fn record_value<'h>(
    def: impl Fn(DefId) -> &'h Def,
    types: &TyTable,
    t: TyId,
) -> Option<TyId> {
    let TyKind::Adt(d, args) = types.kind(t) else {
        return None;
    };
    let Def::Adt(a) = def(*d) else {
        return None;
    };
    // By its whole name: a class of the program may be called `Record` too.
    let record = a.name == velt_common::std_item!(prelude_record, "Record");
    args.get(1).copied().filter(|_| record)
}

/// What the type that [`Source::Viewed`] has for an operation on a record asks.
pub(super) enum Asked {
    /// Of a `Record<K, V>`: may a read of one throw?
    Read(TyId),
    /// Of a `Record<K, V>` shared, which no operation is of: may a write of one be refused?
    Write(TyId),
}

/// The question `t` is, by the type of the record's values.
pub(super) fn asked(p: &Program, types: &TyTable, t: TyId) -> Option<Asked> {
    match types.kind(t) {
        TyKind::Shared(r) => record_value(|d| p.def(d), types, *r).map(Asked::Write),
        _ => record_value(|d| p.def(d), types, t).map(Asked::Read),
    }
}

/// What the operation `i` on a record of the type `t` may do, by the records that may be views
/// (`None`: not known). Of a type parameter's values each instance says.
pub(super) fn source(p: &Program, views: Option<&Viewed>, i: Intrinsic, t: TyId) -> Option<Source> {
    let reads = matches!(i, Intrinsic::RecordViewGet | Intrinsic::RecordViewSync);
    let throws = if reads { Source::View } else { Source::Always };
    let Some(views) = views else {
        return Some(throws);
    };
    let Some(v) = record_value(|d| p.def(d), &p.types, t) else {
        return Some(throws);
    };
    if !views.may_have(p, &p.types, v) {
        return None;
    }
    Some(match (p.types.may_mention(t, Mentions::PARAM), reads) {
        (false, _) => throws,
        (true, true) => Source::Viewed(t),
        (true, false) => Source::Refused(t),
    })
}

/// Is no record of the type `t` a view?
pub(super) fn never(p: &Program, views: &Viewed, t: TyId) -> bool {
    record_value(|d| p.def(d), &p.types, t).is_some_and(|v| !views.may_have(p, &p.types, v))
}

impl Cx<'_> {
    pub(in crate::lower) fn is_record(&self, t: TyId) -> bool {
        record_value(|d| self.hir.def(d), &self.types, t).is_some()
    }

    /// Has the record type `t` keys of the type a view's are?
    pub(super) fn any_view_of(&self, t: TyId) -> bool {
        self.view_record_value(t).is_some()
    }
}
