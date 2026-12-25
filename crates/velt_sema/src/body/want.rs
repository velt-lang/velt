//! What the consumer of a value wants of it.

/// What the consumer of an expression's value does with it (only matters for non-Copy types).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    Move,
    Borrow,
    BorrowMut,
}

/// What an `undefined` would be given for (`FnCx::optional_slots`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OptionalSlot {
    Param,
    Field,
}
