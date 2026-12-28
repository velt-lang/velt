//! What `velt dev` says of a save before the whole program is checked (`early`): the whole check
//! finds it too.

use super::super::warm_harness::{mutate_wrong, Rng};
use super::differential::Differential;
use super::golden;

/// What [`mistakes_in`] counts.
#[derive(Default, Debug)]
struct Counts {
    /// Saves with a mistake that was said at once.
    said: usize,
    /// The others: right ones, and mistakes only the whole check finds.
    not_said: usize,
    /// The errors that were said and that the whole check doesn't find.
    taken_back: Vec<String>,
}

/// `edits` random mistakes in the golden `name`, each from the right program.
fn mistakes_in(name: &str, seed: usize, edits: usize, counts: &mut Counts) {
    let src = golden(name);
    let start = || Differential::start(&[("main.velt", &src)]);
    let Some(mut d) = start() else { return };
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ ((seed as u64 + 1) * 0x1234_5678));
    for _ in 0..edits {
        let Some(wrong) = mutate_wrong(&src, &mut rng) else {
            continue;
        };
        let Some(said) = d.said(&[("main.velt", &wrong)]) else {
            counts.not_said += 1;
            d = start().expect("as before");
            continue;
        };
        counts.said += 1;
        let back = said.into_iter().filter(|(_, found)| !found);
        (counts.taken_back)
            .extend(back.map(|((_, at, what), _)| format!("{name}:{}: {what}", at.0)));
    }
}

/// The warm check knows less of what a promise rejects with and words the type otherwise.
#[test]
fn a_mistake_with_a_promise_in_its_words_is_confirmed() {
    let src = golden("any_held_promises_generic");
    let mut d = Differential::start(&[("main.velt", &src)]).expect("compiles");
    let wrong = src.replacen("b.n++", "b.missingName++", 1);
    let said = d.said(&[("main.velt", &wrong)]).expect("said at once");
    assert!(said.iter().all(|(_, found)| *found), "{said:?}");
}

#[test]
fn a_mistake_said_at_once_is_one_of_the_whole_check() {
    let mut counts = Counts::default();
    let programs = [
        "generator_methods",
        "instanceof_downcast",
        "shared_fn_call",
        "narrow_typeof_printable",
    ];
    for (k, name) in programs.iter().enumerate() {
        mistakes_in(name, k, 4, &mut counts);
    }
    assert!(counts.taken_back.is_empty(), "{counts:#?}");
    assert!(counts.said >= 8, "{counts:?}");
}

/// [`a_mistake_said_at_once_is_one_of_the_whole_check`] over the `lang` goldens of a shard
/// (`super::shard`), `VELT_WARM_EDITS` mistakes each (6). Prints what it counted.
#[test]
#[ignore = "long: hours on one core, run by shards"]
fn mistakes_said_at_once_over_the_goldens() {
    let mut counts = Counts::default();
    let (names, edits) = super::shard();
    for (at, name) in names {
        mistakes_in(&name, at, edits, &mut counts);
    }
    println!("{counts:#?}");
    assert!(counts.taken_back.is_empty());
}
