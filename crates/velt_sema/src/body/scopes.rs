//! What a function body being checked is in: its scopes, its loops and `switch`es, the variables a
//! closure captured and the promise an async function returns.

use rustc_hash::FxHashMap;

use velt_common::Span;

use super::narrow::literal_facts::Known;
use crate::hir::{self, LocalId};

/// An enclosing loop or `switch` (a `break` target).
#[derive(Clone)]
pub(crate) struct LoopCx {
    pub label: Option<String>,
    pub has_continue: bool,
    /// A `switch` (`break` exits it; `continue` skips it and targets the loop around it).
    pub is_switch: bool,
    /// Some `break` targets this entry.
    pub has_break: bool,
    /// A `continue` from inside a `switch` targets this loop: its HIR loop needs a label.
    pub needs_label: bool,
    /// Label given to the HIR loop when the source has none but one is needed.
    pub synth_label: String,
    /// The number of scopes open where the entry starts.
    pub depth: usize,
    /// For a `switch`: the narrowing state at each `break` that leaves it, folded into the
    /// scopes open at the `switch` (`switch::case_bodies` joins them).
    pub break_states: Vec<super::locals::NarrowState>,
    /// What is known at each `continue` of the loop, where that is asked (`for_start`).
    pub continue_states: Option<Vec<super::locals::NarrowState>>,
}

impl LoopCx {
    /// The label of the HIR loop built for this entry.
    pub fn hir_label(&self) -> Option<String> {
        match &self.label {
            Some(l) => Some(l.clone()),
            None if self.needs_label || self.is_switch => Some(self.synth_label.clone()),
            None => None,
        }
    }
}

/// One value a local is known not to hold ([`Scope::excluded`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Excluded {
    Nothing(crate::hir::Nothing),
    Bool(bool),
}

impl Excluded {
    /// Does a null check that holds say so too?
    pub(crate) fn by_non_null(self) -> bool {
        matches!(self, Excluded::Nothing(_))
    }
}

#[derive(Default, Clone)]
pub(crate) struct Scope {
    pub names: FxHashMap<String, LocalId>,
    /// Option locals narrowed to their payload inside this scope.
    pub narrowed: Vec<LocalId>,
    /// `T | null | undefined` locals known not to hold this nothing inside this scope, and union
    /// locals known not to be `true`, or not `false`.
    pub excluded: Vec<(LocalId, Excluded)>,
    /// Union locals narrowed to some of their variants inside this scope (see `narrow::Fact`).
    pub members: Vec<(LocalId, Vec<u32>)>,
    /// Locals known to be of a subclass (`instanceof`), or one of some literals (`literal_facts`).
    pub classes: Vec<(LocalId, Known)>,
    /// Union locals that hold the member they are narrowed to because it was assigned to them
    /// (never a view, `crate::union_views`).
    pub held: Vec<LocalId>,
    /// Facts not assumed inside this scope: their locals are assigned by closures
    /// (`closure_assigned`).
    pub refused: Vec<(LocalId, super::closure_assigned::Refused)>,
    /// Source offset where the scope ends (its locals' visibility, for `crate::ide`).
    pub hi: u32,
}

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
    pub start: super::locals::Narrowing,
}

/// A promise an async function returns (`expr::tasks`, `async_returned`): the `return` stores
/// it in `slot` (`T | null`) and leaves the body's scopes with `break` [`ADOPT_LABEL`]; then
/// `value` (reading `bind`, the promise moved out of `slot`) is returned.
#[derive(Clone)]
pub(crate) struct Adopted {
    pub slot: LocalId,
    pub bind: LocalId,
    pub value: hir::Expr,
}

/// The label of the loop around the body of an async function that returns a promise.
pub(crate) const ADOPT_LABEL: &str = "<adopt>";
