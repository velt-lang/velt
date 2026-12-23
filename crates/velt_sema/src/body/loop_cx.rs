//! The loops and `switch`es around the code being checked.

use super::locals;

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
    pub break_states: Vec<locals::NarrowState>,
    /// What is known at each `continue` of the loop, where that is asked (`for_start`).
    pub continue_states: Option<Vec<locals::NarrowState>>,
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
