//! What a closure being checked knows of a variable it captures.

use velt_common::Span;

use super::locals::Narrowing;
use crate::hir::LocalId;

/// A captured variable of a closure frame.
#[derive(Clone)]
pub(crate) struct CaptureCx {
    pub outer: LocalId,
    pub inner: LocalId,
    pub mutated: bool,
    /// Where the closure first mutates it (for async closures, where that is an error).
    pub mutated_at: Option<Span>,
    /// The variable itself is given a value, not only a part of what it holds.
    pub replaced: bool,
    /// The variable was narrowed where the closure was created, and the closure body starts
    /// from that narrowing (so the body must not assign it).
    pub narrowed: bool,
    /// That narrowing: it holds in the whole body, also past branches that started before the
    /// capture was made (`FnCx::restore_narrowing`).
    pub start: Narrowing,
}
