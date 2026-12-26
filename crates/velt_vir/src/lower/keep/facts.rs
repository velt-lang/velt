//! What versions of functions told ([`super::versions`]), as this pass reads it.

use std::rc::Rc;

use crate::lower::record::Said;
use crate::vir::StaticId;

/// A fact that versions told, as read.
#[derive(Clone)]
pub(super) enum Told {
    /// `calls`: the symbol's number.
    Call(u32),
    /// `names`: the static's kind and key.
    Name(Rc<(String, Said)>),
    /// The static of such a one, once it is there.
    Static(StaticId),
    Fact(Rc<(String, Said)>),
    /// One that says the same whoever tells it, and that this pass was told.
    Known,
}

/// The facts whose teller counts, or that a later one may overwrite: each function tells them.
pub(super) const EACH: [&str; 3] = ["class_glue", "unique_param", "closure_parent"];
