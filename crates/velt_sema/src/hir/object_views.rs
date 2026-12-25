//! The views of objects a program makes.

use velt_common::Span;

use super::{DefId, TyId};

/// The conversions that make an object a view at an object type of another layout
/// (hir_encodings.md): an `AnyTo` at one of `casts`, or in one of `getters`, of
/// an object of type `.0` of one of `pairs` to its `.1`. Any other conversion, and of any
/// other object, makes none.
#[derive(Clone, Debug, Default)]
pub struct ObjectViews {
    pub pairs: Vec<(TyId, TyId)>,
    /// By the span of the value converted.
    pub casts: Vec<Span>,
    pub getters: Vec<DefId>,
    /// The object types no object of another type is copied to: one that isn't a view is no value
    /// of the type (a `TypeError`), as a write to the copy would be lost.
    pub uncopied: Vec<TyId>,
}
