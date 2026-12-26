//! The questions about the whole program that decide whether a build takes std's functions made ahead
//! (veltc's driver/piece.rs) at all: many of std's functions ask them, and few programs have
//! another answer than the usual one. What is asked is what a program does, not what of std is
//! loaded, which goes by how std was read. A function made ahead asks them itself too; this is so that a
//! program that is another takes none, not some.

use super::names::put_bytes;
use crate::lower::record::Say as _;

/// Each with whether its usual answer is yes; `any_impl` says which implementation.
const SWITCHES: [(&str, bool); 9] = [
    ("array_views", true),
    ("proxy_types", true),
    ("proxy_roots", true),
    ("has_lock_set", false),
    ("lock_roots", true),
    ("extra_keys", true),
    ("proxy_field_errors", false),
    ("any_calls_throw", false),
    ("any_impl", true),
];

/// The questions, as [`super::KeptFunctions::find`] asks one, each with its place in the list.
pub fn gate_questions() -> impl Iterator<Item = (usize, Vec<u8>)> {
    SWITCHES.iter().enumerate().map(|(i, (what, _))| {
        let mut question = vec![];
        put_bytes(what.as_bytes(), &mut question);
        super::names::put_plain(&().say(), &mut question);
        (i, question)
    })
}

/// Is `answer` the usual one to question `i`?
pub fn is_usual(i: usize, answer: &[u8]) -> bool {
    let Some((_, yes)) = SWITCHES.get(i) else {
        return false;
    };
    super::names::says_something(answer) == *yes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A yes or no and a list are told apart from none.
    #[test]
    fn the_usual_answers() {
        let bytes = |said| {
            let mut out = vec![];
            super::super::names::put_plain(&said, &mut out);
            out
        };
        assert!(is_usual(0, &bytes(true.say())));
        assert!(!is_usual(0, &bytes(false.say())));
        assert!(is_usual(3, &bytes(false.say())));
        assert!(!is_usual(3, &bytes(true.say())));
        assert!(!is_usual(8, &bytes(().say())));
        assert!(!is_usual(SWITCHES.len(), &bytes(true.say())));
        assert_eq!(gate_questions().count(), SWITCHES.len());
    }
}
