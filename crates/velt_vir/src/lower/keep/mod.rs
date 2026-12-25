//! Functions kept from an earlier build (#5249).
//!
//! While a function is lowered, record.rs notes what it asked about the program, with the answers,
//! and what it told the rest of the lowering. In the next build a function whose questions all
//! have the same answers again need not be lowered. Here is the first half of that: a question,
//! read back from how it was noted (unsay.rs), is asked again (again.rs).

mod again;
mod unsay;

pub(super) use again::report;
pub(super) use unsay::Unsay;

pub(super) fn changing(what: &str) -> bool { again::CHANGING.contains(&what) }
