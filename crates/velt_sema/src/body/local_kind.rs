//! What a local is in its function.

/// Role of a local in its function (drives mutability and move-out rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LocalKind {
    Let,
    Const,
    /// `using` / `await using`: a `const` that stays in place until the end of its block (it
    /// cannot be moved out; `crate::moves`).
    Using,
    Param,
    This,
    Temp,
    /// Pattern binding of a `match` arm or destructuring `let` (binding mode is inferred).
    Bind,
    /// `for...of` element binding (borrows the element).
    Elem,
    /// A captured variable inside a closure body.
    Capture,
}
