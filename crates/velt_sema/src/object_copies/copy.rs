//! The conversions that copied a value ([`Copy`]), for `super::check`.

use velt_common::Span;

use crate::hir::{DefId, TyId};

/// One conversion that copied the fields `fields` of a `from` value into a new `to`.
#[derive(Clone)]
pub(crate) struct Copy {
    pub from: TyId,
    pub to: TyId,
    pub fields: Vec<String>,
    /// The optional fields of `to` the source doesn't have: the copy leaves them absent.
    pub absent: Vec<String>,
    pub span: Span,
    /// The source as written (`ab`, `p.owner`), for the fix.
    pub source: Option<String>,
    /// The source is a literal nothing else refers to: only the copy's shape can show.
    pub fresh: bool,
    /// The copy has the source's fields in the source's order, of the same types: of a fresh
    /// source, printing, serializing, listing the keys of or spreading the copy shows what the
    /// original would (an optional field the source lacks is absent in the copy).
    pub in_order: bool,
    /// Made per instantiation of a generic body (`T & { tag }` as `T`, lowered from an
    /// `Upcast`): `crate::copy_flow` does not follow it, so any value converted to a dynamic type
    /// whose type holds `to` may be it.
    pub generic: bool,
    /// `x as Record<K, V>` of an object with fields: the record holds a copy of the fields, and
    /// has no view (`FnCx::comparable_cast`).
    pub record: bool,
    /// Made by a generic `Object.assign` (`Ctx::reduce_assign`): the copy has the sources'
    /// fields too, which Node's target has as well (`assign::source_seen`).
    pub assign: bool,
    /// An object literal whose spread gives fields that `to`, the type it is checked as, has no
    /// place for (`FnCx::note_lost_fields`, #6344).
    pub literal: bool,
    /// A record copy of a call's result (`await` of one too): the functions called. Where each
    /// returns a new record no other code holds, nothing can tell the copy from it (#5945).
    pub callees: Vec<DefId>,
}
