//! What is asked of the program's own code more than once in a load, kept with it ([`crate::Loaded`]).

use std::cell::OnceCell;

/// Answers about the code outside std, kept once somebody asked.
#[derive(Default)]
pub struct OwnCode {
    /// Has it a class with a `get message()` that may extend `Error`?
    pub error_getters: OnceCell<bool>,
    pub uses: OnceCell<OwnUses>,
}

/// What it has of the things that bring much of std into a program.
#[derive(Clone, Copy, Default)]
pub struct OwnUses {
    /// A regular expression.
    pub regex: bool,
    /// `JSON.parse` or `JSON.stringify`.
    pub json: bool,
    /// An `async` function.
    pub tasks: bool,
    /// A class with a `get message()`.
    pub message_getter: bool,
}
