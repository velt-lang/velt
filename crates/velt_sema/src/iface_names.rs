//! What a program calls the interfaces sema makes: of a generic function type (`crate::generic_fns`), an
//! intersection, a `Pick` or an object bound (`crate::synth_ifaces`, `crate::intersection_members`), an
//! object literal. They have no name of their own but their text as a diagnostic shows it, and two types
//! can share that: it leaves out what the type parameters of a generic function type extend, and the
//! modules of the classes it names. The symbols of the code made for a type are made of its name, so a
//! function of one name had two bodies, in two programs or beside each other (#7066).
//!
//! The name in the program is the text and a digest of the members (`Ctx::canon_iface_digest`). The digest
//! is the same in every program; the text has the letters of the type parameters, and the alias, the
//! program wrote first, so one type can have two names in two programs. Two types of a program alike in
//! all that the digest is of (each spelling of `{ on: () => void }` as a bound is a type of its own) have
//! one name: lowering tells their symbols apart as it does any it meets twice (`$dup2`), by which
//! `velt dev` and the caches know that such a name says nothing of another program.

use crate::ctx::Ctx;
use crate::hir::DefId;

/// Is `name`, an interface's qualified name, a text, not the name of a declaration? One of those ends in
/// an identifier after its module's path, which may have any character a file's name has.
pub(crate) fn is_text(name: &str) -> bool {
    let own = name.rsplit("::").next().unwrap_or(name);
    own.contains(['(', '{', '<', '&', ' ', '"', '>'])
}

/// The name of interface `d`, called `name` in the check, in the program.
pub(crate) fn in_program(cx: &Ctx, d: DefId, name: &str) -> String {
    match is_text(name) {
        true => format!("{name}@{:016x}", cx.canon_iface_digest(d)),
        false => name.to_string(),
    }
}

#[cfg(test)]
#[path = "iface_names_tests.rs"]
mod tests;
