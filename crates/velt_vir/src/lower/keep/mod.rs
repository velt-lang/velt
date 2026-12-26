//! Functions kept from an earlier build (#5249).
//!
//! While a function is lowered, record.rs notes what it asked about the program, with the answers,
//! and what it told the rest of the lowering. In the next build a function whose questions all
//! have the same answers again need not be lowered. Here is the first half of that: a question,
//! read back from how it was noted (unsay.rs), is asked again (again.rs), and a function whose
//! answers are the same is taken over (take.rs).

mod again;
mod beside;
#[cfg(test)]
mod cx_fields_tests;
mod facts;
mod frame;
mod gate;
mod heads;
mod linked;
#[cfg(test)]
mod linked_tests;
mod names;
#[cfg(test)]
mod names_tests;
mod places;
mod statics;
mod take;
mod unfit;
mod unsay;
mod versions;
mod works;

pub use crate::lower::record::RECORDS as RECORDS_ASKED;
pub(super) use again::report;
pub(super) use beside::Beside;
pub use gate::{gate_questions, is_usual};
pub use heads::head_for_callers;
pub use linked::declare_linked;
pub(super) use unsay::Unsay;
pub(super) use versions::Keeper;
pub use versions::{
    Found, KeptAndMade, KeptFunctions, KeptVersion, MadeFunction, NeverKept, PassEnd,
};
