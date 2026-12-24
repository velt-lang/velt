//! Functions kept from an earlier build (#5249).
//!
//! While a function is lowered, record.rs notes what it asked about the program, with the answers,
//! and what it told the rest of the lowering. In the next build a function whose questions all
//! have the same answers again need not be lowered.
//! A [`Book`] has the questions of every function of a program, spelled so that they hold in
//! others (rows.rs, works.rs) and with prints of the answers (prints.rs), and the functions' code
//! (code.rs, statics.rs). It is read back in another program (read.rs), where each question is
//! asked again (again.rs). Where all answers are the same, the function tells what it told and its
//! code is the book's (shelf.rs).

mod again;
mod book;
mod check;
mod code;
mod prints;
mod read;
mod rows;
mod shelf;
mod statics;
mod unsay;
mod works;

pub use book::Book;
pub(super) use check::report;
pub(super) use prints::Prints;
pub(super) use rows::Writer;
pub(super) use shelf::Shelf;
pub(super) use unsay::Unsay;
