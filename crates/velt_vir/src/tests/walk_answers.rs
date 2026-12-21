//! The many-threads walk's questions about a type (lower/transfer.rs `reaches_fn`,
//! `walk_reenters`) are answered once per lowering pass: every walk glue of the type asks them
//! again, and answering each from scratch made debug lowering about 1% slower at 10k lines
//! (#5278).

use rustc_hash::FxHashMap;

use crate::lower::WALK_ANSWERS;

use super::std_src::check_src;

/// Locks over a tree whose nodes point back at their parents and hold a function value, and over
/// a list: their walks ask about the same classes in several glue functions.
const LOCKS: &str = include_str!("../../../../tests/golden/lang/lock_walk_cycles.velt");

#[test]
fn each_walk_question_is_answered_once_per_pass() {
    let hir = check_src(LOCKS);
    WALK_ANSWERS.with(|w| w.borrow_mut().clear());
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let answers = WALK_ANSWERS.with(|w| std::mem::take(&mut *w.borrow_mut()));
    for question in ["reaches_fn", "walk_reenters"] {
        assert!(
            answers.iter().any(|(_, q, _)| *q == question),
            "the program's walks ask `{question}`"
        );
    }
    let mut times: FxHashMap<&(usize, &str, String), usize> = FxHashMap::default();
    for a in &answers {
        *times.entry(a).or_default() += 1;
    }
    let again: Vec<_> = times.iter().filter(|(_, &n)| n > 1).collect();
    assert!(
        again.is_empty(),
        "answered more than once in a pass (pass, question, type: times): {again:?}"
    );
}
