//! Functions kept from an earlier build (#5249).
//!
//! While a function is lowered, record.rs notes what it asked about the program, with the answers,
//! and what it told the rest of the lowering. In the next build a function whose questions all
//! have the same answers again need not be lowered. Here is what that takes but the code itself:
//! a [`Book`] has the questions of every function of a program, spelled so that they hold in
//! others (rows.rs, works.rs) and with prints of the answers (prints.rs). It is read back in
//! another program (read.rs), where each question is asked again (again.rs).

mod again;
mod book;
mod check;
mod prints;
mod read;
mod rows;
mod unsay;
mod works;

pub(super) use check::report;
pub(super) use prints::Prints;
pub(super) use unsay::Unsay;
