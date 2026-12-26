//! Functions of std that an object the build links defines ([`KeptVersion::linked`]): the program
//! has a declaration of each it takes, in place of a kept function's stand-in and code.
//!
//! The object has its own copy of all that such a function calls and names, so nothing of that is
//! the program's to make, and its version doesn't tell of it ([`OBJECTS_OWN`]). What it does tell is
//! what the rest of the program is lowered by, as any function tells it.

use super::versions::KeptVersion;
use crate::lower::entries::LINKED_PREFIX;
use crate::lower::header::Header;
use crate::lower::{Cx, Work};
use crate::vir::{Function, Linkage};

/// The facts about a function's code that are the object's own matter: what it calls, which tables
/// and texts it names, its variables for a debugger.
pub(super) const OBJECTS_OWN: [&str; 4] =
    [super::versions::CALLS, super::versions::NAMES, "callee", "debug_type"];

impl KeptVersion<'_> {
    /// Can this linked version, whose symbol and signature are `head`, stand for `work` in the
    /// program `cx`: does the program call it as the object defines it? What differs, if not.
    pub(super) fn callable(&self, cx: &mut Cx, work: &Work, head: &Function) -> Result<(), String> {
        let Some(Header { params, ret }) = cx.header(work) else {
            return Err("a function of its own kind".into());
        };
        if (&params, ret) != (&head.params, head.ret) {
            return Err("another signature".into());
        }
        if head.linkage != Linkage::Internal || head.is_poll {
            return Err("a function that something else finds by its symbol".into());
        }
        Ok(())
    }
}

/// The declaration of the function whose symbol and signature `head` has. Nothing is assumed of what
/// it does with its parameters.
pub(super) fn declaration(head: Function) -> Function {
    let symbol = format!("{LINKED_PREFIX}{}", head.symbol);
    let mut f = Function::new(symbol, head.params, head.ret, Linkage::Import);
    // What its callers' code is laid out by: a call that hardly ever happens, or never returns.
    (f.cold, f.rare) = (head.cold, head.rare);
    f
}
